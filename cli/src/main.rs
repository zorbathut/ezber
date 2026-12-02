//! `shuhari-cli`: import an Anki collection, hand decks over, set up the model, review without a UI, report on the store, and sync it with a server.
//!
//! Every command needs `--data-dir`; there is no default location. Every time printed is UTC. A mistake the user can fix is printed as one line with a non-zero exit; anything else is a bug and panics. Commands that only report open the store read-only; those that append take the store's lock for writing.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand, ValueEnum};
use shuhari_core::Error;
use shuhari_core::anki_package::PackageLimits;
use shuhari_core::anki_snapshot::SnapshotStored;
use shuhari_core::answer_time::{ANSWER_TIME_OBSERVATIONS_MIN, AnswerSecondsSource};
use shuhari_core::card_browse::{CardBrowseSource, CardBrowseState, CardBrowseStatus};
use shuhari_core::deck_cost::DeckCost;
use shuhari_core::deck_handover::{CardLeftTo, ConflictKind};
use shuhari_core::deck_import::{DeckImportOptions, DeckImportPlan, deck_imports_stale};
use shuhari_core::efficiency::{
    EfficiencyKeyPart, EfficiencyNotReady, EfficiencyReferenceNone, EfficiencyStatus,
};
use shuhari_core::env::{Clock, Moment, Random, env_retired_check};
use shuhari_core::event::{
    EventBody, EventClient, EventImport, EventLearningConfirm, EventModelFitChosen,
    EventModelFitKeptReason, EventModelFitRequest, EventModelSource, EventRevealButton,
    EventSchedulerReason, card_id_anki, card_id_anki_parse,
};
use shuhari_core::event_ledger::EventNotInForce;
use shuhari_core::guessable::{GUESSABLE_ANSWER_SHARE_MIN, GUESSABLE_DECK_CARDS_MIN};
use shuhari_core::history::{Grade, HISTORY_LAPSE_GAP_MIN_MS, HistoryRowRole};
use shuhari_core::indicator::{
    INDICATOR_DECK_RATE_DAYS, INDICATOR_REFERENCE_CARDS_MIN, INDICATOR_REFERENCE_COLLECTION_MIN,
    INDICATOR_URGENT_MINUTES_MIN, Indicator, IndicatorDeckHeld, IndicatorEfficiency,
    IndicatorLevel, IndicatorMinimum, IndicatorReason, IndicatorReasonGuessable,
    IndicatorReasonNew, IndicatorReasonSum, IndicatorReference, IndicatorReferenceKind,
    IndicatorReferenceUnknown, IndicatorUnfinished, indicator_urgent_cutoff,
};
use shuhari_core::model::{
    MODEL_DAY_MS, MODEL_FIT_SEEDS_DEFAULT, MODEL_FIT_SEEDS_MAX, ModelCrossing, ModelSeedOutcome,
    model_fit_seeds, model_fit_threads,
};
use shuhari_core::model_fingerprint::{
    MODEL_FINGERPRINT_LAPSE_THRESHOLD, MODEL_FINGERPRINT_RECALL_AFTER_MS,
    MODEL_FINGERPRINT_TWO_PASSES_GAP_MS, MODEL_WORKLOAD_DAYS, ModelChange, ModelFingerprint,
    ModelFitKind, ModelWorkload,
};
use shuhari_core::model_source::{
    MODEL_FIT_MARGIN_OTHER_KIND, MODEL_FIT_MARGIN_SAME_KIND, ModelRefitDue,
};
use shuhari_core::scheduler::{
    SCHEDULER_AHEAD_RECALL_MAX, SCHEDULER_LAPSE_RETURN_SHOWINGS, SCHEDULER_LEARNING_HOLD_MS,
    SCHEDULER_NEW_CARD_FIRST_DAY_MINUTES, SchedulerAsk, SchedulerChoice, SchedulerIntakeState,
    SchedulerLapseReturns, SchedulerLearners, SchedulerOffer, SchedulerWait,
};
use shuhari_core::session::{
    Session, SessionEfficiency, SessionFitted, SessionModelRefit, SessionModelStatus, SessionNext,
    SessionOutlook, SessionStatus, SessionWritten,
};
use shuhari_core::settings::{Settings, SettingsChange};
use shuhari_core::store::{AnkiImportReplace, DeckImportDone, Store, StoreBackup, StoreOpenMode};
use shuhari_core::store_event::{EventRecord, event_export_jsonl};
use shuhari_core::store_file::{FileKind, FileRef};
use shuhari_core::template::MediaBase;
use shuhari_sync::account::{AccountJoined, account_join, account_password_change};
use shuhari_sync::config::{
    sync_config_read, sync_config_write, sync_server_url_check, sync_user_check,
};
use shuhari_sync::http::server_url_check;
use shuhari_sync::protocol::protocol_password_from_file;
use shuhari_sync::{SyncEnd, SyncError, SyncRemote, SyncRound, SyncWarning, sync_round};

/// The CLI shows no card frames; media URLs in what it renders only need to be well-formed.
const CLI_MEDIA_BASE: &str = "shuharimedia://localhost/";

/// How many cards on offer `next` lists.
const NEXT_CANDIDATES_SHOWN: usize = 10;

/// How many waiting lapse returns and learners `next` lists.
const NEXT_RETURNING_SHOWN: usize = 10;

#[derive(Parser)]
#[command(name = "shuhari-cli", about = "Shuhari command-line tools")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Args)]
struct DataDir {
    /// Absolute path of the Shuhari data directory.
    #[arg(long)]
    data_dir: PathBuf,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
enum RevealArg {
    Show,
    Stuck,
}

#[derive(Subcommand)]
enum Command {
    /// Import an Anki collection and its media (read only; Anki must be closed). Creates the store in a new or empty directory.
    Import {
        #[command(flatten)]
        data: DataDir,
        /// Path of the collection file, e.g. `.../Anki2/User 1/collection.anki2`.
        #[arg(long)]
        collection: PathBuf,
        /// Import even when the import in force is a deck import, whose cards the collection may not hold: they are dropped, and what deck imports changed is undone.
        #[arg(long)]
        replace_everything: bool,
    },
    /// Merge an Anki deck package (`.apkg`, as current Anki exports a deck) into the collection in force, and print what it did. Creates the store in a new or empty directory. Decks it creates are handed over to Shuhari.
    DeckImport {
        #[command(flatten)]
        data: DataDir,
        #[arg(long)]
        package: PathBuf,
        /// Delete the cards of the decks merged that the package does not hold, and notes left with no card.
        #[arg(long)]
        remove_missing: bool,
        /// Print what the import would do, and write nothing.
        #[arg(long)]
        preview: bool,
    },
    /// Summarise the store: events, the latest import, media, unsupported cards, conflicts, decks handed over, the model and the settings. Writes nothing but the index cache.
    Status {
        #[command(flatten)]
        data: DataDir,
    },
    /// Write the whole event log to stdout as JSON lines, payloads verbatim. Reads only the log.
    ExportEvents {
        #[command(flatten)]
        data: DataDir,
    },
    /// List the decks of the latest import with their cards and whether they are handed over.
    Decks {
        #[command(flatten)]
        data: DataDir,
    },
    /// Hand one deck (by Anki id, not its subdecks) over to Shuhari; for a deck already handed over, refresh which of its cards Anki has suspended. There is no handing back.
    Handover {
        #[command(flatten)]
        data: DataDir,
        #[arg(long)]
        deck: i64,
    },
    /// Show the settings, or record new ones (a value not given keeps its current one).
    Settings {
        #[command(flatten)]
        data: DataDir,
        #[command(flatten)]
        change: SettingsArgs,
    },
    /// Make condition C4 of a research frozen file (e.g. `research/frozen/owner-2026-11-10.json`) the model in use.
    ModelLoad {
        #[command(flatten)]
        data: DataDir,
        #[arg(long)]
        frozen: PathBuf,
    },
    /// Make the library's default FSRS-7 parameters the model in use, for a collection with too little data to fit. They are no fit of the reviews: the app fits the model by itself as soon as the history is enough to train.
    ModelDefault {
        #[command(flatten)]
        data: DataDir,
    },
    /// Fit the model to every review in the store with seeds 1 to --seeds, and make the fit with the lowest loss the model in use unless the model in use is as good on the same reviews (within the margin); either way the attempt is recorded. Refused, writing nothing, when there is too little data (see model-default).
    Fit {
        #[command(flatten)]
        data: DataDir,
        /// How many training seeds to try.
        #[arg(long, default_value_t = MODEL_FIT_SEEDS_DEFAULT, value_parser = clap::value_parser!(u64).range(1..=MODEL_FIT_SEEDS_MAX))]
        seeds: u64,
    },
    /// Build the efficiency table for the model and settings in use (the model's estimate of what reviewing a card before it is due is worth), on every processor, and keep it in the index. Takes seconds; writes nothing but the index cache. A refit or a change of threshold or re-show gap needs it built again.
    EfficiencyBuild {
        #[command(flatten)]
        data: DataDir,
    },
    /// Show what the scheduler would pick now and why, every card on offer, and the cards waiting. Writes nothing.
    Next {
        #[command(flatten)]
        data: DataDir,
    },
    /// List the cards of the import in force a search finds (every word of the query in a card's question, answer, fields, tags or deck name, case aside), one per line: card, deck, state, question; or, with --card, one card in full. Writes nothing.
    Browse {
        #[command(flatten)]
        data: DataDir,
        /// The words to search for; every card without.
        #[arg(long, conflicts_with = "card")]
        query: Option<String>,
        /// How many cards to list at most.
        #[arg(long, default_value_t = 50, conflicts_with = "card", value_parser = clap::value_parser!(u64).range(1..))]
        limit: u64,
        /// Show this card in full, as `anki:<id>` or the bare Anki id.
        #[arg(long)]
        card: Option<String>,
    },
    /// Show the model's view of one card now.
    Predict {
        #[command(flatten)]
        data: DataDir,
        /// The card, as `anki:<id>` or the bare Anki id.
        #[arg(long)]
        card: String,
    },
    /// Run one whole review of the card the scheduler picks (or, with --new, a new card), timing every step by the clock, and print the events it appended. The review is marked as scripted.
    ReviewOnce {
        #[command(flatten)]
        data: DataDir,
        #[arg(long, value_enum)]
        reveal: RevealArg,
        /// 1 (Again) to 4 (Easy); required with --reveal show, refused with --reveal stuck.
        #[arg(long, value_parser = clap::value_parser!(u8).range(1..=4))]
        grade: Option<u8>,
        /// Ask for a new card, whatever is due.
        #[arg(long)]
        new: bool,
        /// Mark the grade as a guess; refused with --reveal stuck.
        #[arg(long)]
        guessed: bool,
    },
    /// Set up sync with a server: its URL (https://; http:// is taken with a warning, unless to this machine), the user name, and a file holding the password (never the command line). The first device of an account also gives the setup code the server's operator printed, and chooses the password (at least 12 characters); every other device gives the password only. Creates the store if the directory is new or empty, for a device joining with nothing yet.
    SyncSetup {
        #[command(flatten)]
        data: DataDir,
        #[arg(long)]
        server: String,
        #[arg(long)]
        user: String,
        #[arg(long)]
        password_file: PathBuf,
        /// A file holding the account's setup code: for the first device only.
        #[arg(long)]
        setup_code_file: Option<PathBuf>,
    },
    /// Give the account a new password (at least 12 characters), from a file. Every other device stops syncing until it is set up again with the new password.
    SyncPassword {
        #[command(flatten)]
        data: DataDir,
        #[arg(long)]
        new_password_file: PathBuf,
    },
    /// Sync once with the server set up: send this store's events and the files they need, take in the server's, and fetch the media the cards reference.
    Sync {
        #[command(flatten)]
        data: DataDir,
    },
    /// Replace the grade of a review, its guess mark, or both, by its event id; at least one is needed.
    Correct {
        #[command(flatten)]
        data: DataDir,
        #[arg(long)]
        review: String,
        #[arg(long, value_parser = clap::value_parser!(u8).range(1..=4))]
        grade: Option<u8>,
        /// Whether the grade was a guess.
        #[arg(long, value_parser = clap::value_parser!(bool))]
        guessed: Option<bool>,
    },
}

/// The settings `settings` can change, each kept when not given.
#[derive(Args)]
struct SettingsArgs {
    /// Recall below which a card is due, strictly between 0 and 1.
    #[arg(long)]
    recall_threshold: Option<f32>,
    /// The least time before a card is shown again, in milliseconds; a card in its first day comes back after it until its first successful recall.
    #[arg(long)]
    reshow_gap_ms: Option<i64>,
    /// How a new card's confirmation delay is chosen: randomised (each card a minute or ten by its own draw, half each) or fixed at 1m or 10m.
    #[arg(long, value_parser = clap::builder::PossibleValuesParser::new(EventLearningConfirm::WORDS))]
    learning_confirm: Option<String>,
    /// The least amount of work worth sitting down for, in minutes.
    #[arg(long)]
    amount_min_minutes: Option<f64>,
    /// More memory-saving work than this waiting, in minutes, means work now.
    #[arg(long)]
    amount_max_minutes: Option<f64>,
    /// The urgent cut-off, as a multiple of the indicator's reference rate of memory saved per minute.
    #[arg(long)]
    urgent_reference_multiple: Option<f64>,
    /// Target study minutes per rolling 24 hours.
    #[arg(long)]
    daily_target_minutes: Option<f64>,
    /// The cut-offs of the model's estimate of work efficiency, relative to a review at the threshold: good above fair above low.
    #[arg(long)]
    efficiency_good: Option<f64>,
    #[arg(long)]
    efficiency_fair: Option<f64>,
    #[arg(long)]
    efficiency_low: Option<f64>,
    /// How many reviews the last fit attempt has not seen make the app refit the model by itself; 0 for no refits, though the app still makes a first fit while no fitted model is in use (none, or the library's defaults).
    #[arg(long)]
    refit_after_reviews: Option<u64>,
}

impl SettingsArgs {
    fn change(&self) -> SettingsChange {
        SettingsChange {
            recall_threshold: self.recall_threshold,
            reshow_gap_ms: self.reshow_gap_ms,
            // One of the vocabulary's words: clap refuses any other.
            learning_confirm: self
                .learning_confirm
                .clone()
                .map(EventLearningConfirm::from),
            amount_min_minutes: self.amount_min_minutes,
            amount_max_minutes: self.amount_max_minutes,
            urgent_reference_multiple: self.urgent_reference_multiple,
            daily_target_minutes: self.daily_target_minutes,
            efficiency_good: self.efficiency_good,
            efficiency_fair: self.efficiency_fair,
            efficiency_low: self.efficiency_low,
            refit_after_reviews: self.refit_after_reviews,
        }
    }
}

/// Appends one formatted line to a `String`.
macro_rules! out_line {
    ($out:expr, $($arg:tt)*) => {{
        $out.push_str(&format!($($arg)*));
        $out.push('\n');
    }};
}

struct ClockSystem;

impl Clock for ClockSystem {
    fn now(&mut self) -> Moment {
        let now = chrono::Local::now();
        Moment {
            time_ms: now.timestamp_millis(),
            utc_offset_minutes: now.offset().local_minus_utc() / 60,
        }
    }
}

struct RandomSystem;

impl Random for RandomSystem {
    fn bytes_16(&mut self) -> [u8; 16] {
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes).expect("the operating system's random source failed");
        bytes
    }
}

enum Failure {
    User(String),
    Bug(Error),
}

impl From<SyncError> for Failure {
    fn from(error: SyncError) -> Failure {
        match error {
            SyncError::Core(error) => Failure::from(error),
            other => Failure::User(other.to_string()),
        }
    }
}

impl From<Error> for Failure {
    fn from(error: Error) -> Failure {
        match error {
            Error::User(error) => Failure::User(error.to_string()),
            Error::Output(error) => Failure::User(format!("writing output: {error}")),
            other => Failure::Bug(other),
        }
    }
}

fn data_dir_check(data: &DataDir) -> Result<&Path, Failure> {
    if !data.data_dir.is_absolute() {
        return Err(Failure::User(format!(
            "--data-dir must be an absolute path, got {}",
            data.data_dir.display()
        )));
    }
    Ok(&data.data_dir)
}

/// Reports on stderr what opening the store did.
fn opened_report(store: &Store) {
    let opened = store.opened();
    if opened.created {
        eprintln!("created a new store");
    }
    if opened.tmp_swept > 0 {
        eprintln!("removed {} leftover scratch files", opened.tmp_swept);
    }
    match &opened.backup {
        StoreBackup::Written(path) => eprintln!("backed up the event log to {}", path.display()),
        StoreBackup::Failed(error) => {
            eprintln!("warning: could not back up the event log: {error}")
        }
        StoreBackup::Skipped | StoreBackup::NotNeeded => {}
    }
}

fn index_rebuilt_report(store: &Store) {
    // A new store always builds its (empty) index; that is not news.
    if let Some(reason) = store.index_rebuilt().filter(|_| !store.opened().created) {
        eprintln!("rebuilt the index: {reason}");
    }
}

/// The CLI as the writer of the events it appends.
fn client() -> EventClient {
    EventClient {
        name: env!("CARGO_PKG_NAME").to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        build: option_env!("SHUHARI_BUILD_ID").map(str::to_string),
        extra: Default::default(),
    }
}

fn store_open(data: &DataDir, mode: StoreOpenMode) -> Result<Store, Failure> {
    let store = Store::open(
        data_dir_check(data)?,
        mode,
        Box::new(ClockSystem),
        Box::new(RandomSystem),
        client(),
    )?;
    opened_report(&store);
    Ok(store)
}

fn session_open(data: &DataDir, mode: StoreOpenMode) -> Result<Session, Failure> {
    let base = MediaBase::new(CLI_MEDIA_BASE).expect("the CLI's media base is valid");
    Ok(Session::new(store_open(data, mode)?, base))
}

/// Writes to stdout, turning a closed pipe into a reported failure rather than a panic.
fn stdout_write(text: &str) -> Result<(), Failure> {
    let mut stdout = std::io::stdout().lock();
    stdout
        .write_all(text.as_bytes())
        .and_then(|()| stdout.flush())
        .map_err(|error| Failure::from(Error::Output(error)))
}

/// A recorded time as text; one recorded by another device with an offset or time out of range is shown raw rather than refused.
fn moment_text(time_ms: i64, utc_offset_minutes: i64) -> String {
    let offset = i32::try_from(utc_offset_minutes)
        .ok()
        .and_then(|minutes| minutes.checked_mul(60))
        .and_then(chrono::FixedOffset::east_opt);
    match (chrono::DateTime::from_timestamp_millis(time_ms), offset) {
        (Some(time), Some(offset)) => time
            .with_timezone(&offset)
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, false),
        _ => format!("time {time_ms} ms, UTC offset {utc_offset_minutes} min (out of range)"),
    }
}

/// A time with no recorded offset, in UTC.
fn time_text(time_ms: i64) -> String {
    moment_text(time_ms, 0)
}

fn import_summary_text(
    out: &mut String,
    event: &EventRecord,
    import: &EventImport,
    snapshot: &str,
) {
    out_line!(
        out,
        "import (event {}, {})",
        event.seq,
        time_text(event.time_ms)
    );
    out_line!(out, "  source: {}", import.source_path);
    if import.source_path_canonical != import.source_path {
        out_line!(
            out,
            "  source, links resolved: {}",
            import.source_path_canonical
        );
    }
    out_line!(out, "  snapshot: {} ({snapshot})", import.snapshot_sha256);
    out_line!(out, "  anki schema version: {}", import.anki_schema_version);
    out_line!(
        out,
        "  rows: revlog {}, cards {}, notes {}, decks {}, notetypes {}, graves {}",
        import.rows_revlog,
        import.rows_cards,
        import.rows_notes,
        import.rows_decks,
        import.rows_notetypes,
        import.rows_graves
    );
    out_line!(
        out,
        "  revlog against earlier imports: new {}, changed {}, vanished {}, reappeared {}",
        import.revlog_new,
        import.revlog_changed,
        import.revlog_vanished,
        import.revlog_reappeared
    );
    match (
        &import.media_dir,
        import.media_dir_present,
        import.media_referenced,
        import.media_stored_new,
        import.media_missing,
    ) {
        (Some(_), Some(_), Some(referenced), Some(stored_new), Some(missing))
            if import.deck_import.is_some() =>
        {
            out_line!(
                out,
                "  media: the earlier import's files with the package's added, {} in all; referenced {referenced}, stored new {stored_new}, missing {missing}",
                import
                    .media_files
                    .map_or_else(|| "not recorded".to_string(), |files| files.to_string())
            );
        }
        (Some(dir), Some(present), Some(referenced), Some(stored_new), Some(missing)) => {
            out_line!(
                out,
                "  media folder: {dir}{}",
                if present {
                    ""
                } else {
                    " (absent: every referenced file counts as missing)"
                }
            );
            out_line!(
                out,
                "  media: referenced {referenced}, stored new {stored_new}, missing {missing}"
            );
            if let (Some(files), Some(skipped)) = (import.media_files, import.media_skipped) {
                out_line!(
                    out,
                    "  media folder: {files} regular files, all kept; {skipped} other entries skipped (symbolic links are never followed)"
                );
            }
        }
        _ => out_line!(out, "  media: not recorded (imported before media was)"),
    }
    if let Some(manifest) = &import.media_manifest_sha256 {
        out_line!(out, "  media manifest: {manifest}");
    }
    if let Some(unsupported) = import.cards_unsupported {
        out_line!(out, "  cards Shuhari cannot render: {unsupported}");
    }
    if let (Some(kept), Some(dropped)) = (import.conflicts_kept, import.conflicts_dropped) {
        out_line!(
            out,
            "  Anki rows after a handover: {kept} graded (kept), {dropped} other (left out of the model)"
        );
    }
    if let Some(deck) = &import.deck_import {
        out_line!(
            out,
            "  a deck import of {} (sha256 {}), merged into {}",
            deck.package_file_name,
            deck.package_sha256,
            match &deck.base_import_event_id {
                Some(base) => format!("the collection of import {base}"),
                None => "nothing (the store's first import)".to_string(),
            }
        );
    }
    if let (Some(left), Some(missing)) = (import.handover_cards_left, import.handover_decks_missing)
    {
        out_line!(
            out,
            "  handed-over decks: {left} cards no longer in their deck, {missing} decks no longer in the collection"
        );
    }
}

fn import_run(data: &DataDir, collection: &Path, replace_everything: bool) -> Result<(), Failure> {
    let started = std::time::Instant::now();
    let (store, imported) = Store::open_and_import(
        data_dir_check(data)?,
        collection,
        if replace_everything {
            AnkiImportReplace::Everything
        } else {
            AnkiImportReplace::IfNoDeckImport
        },
        Box::new(ClockSystem),
        Box::new(RandomSystem),
        client(),
    )?;
    opened_report(&store);
    index_rebuilt_report(&store);
    let snapshot = match imported.snapshot {
        SnapshotStored::New => "stored new",
        SnapshotStored::Existing => "identical to an earlier one; nothing stored",
        SnapshotStored::Replaced => "an earlier copy was damaged and has been replaced",
    };
    let mut out = String::new();
    import_summary_text(&mut out, &imported.event, &imported.summary, snapshot);
    if let Some(later) = &imported.not_in_force {
        out_line!(out, "  {later}");
    }
    eprintln!("import took {:.2} s", started.elapsed().as_secs_f64());
    stdout_write(&out)
}

fn deck_import_run(
    data: &DataDir,
    package: &Path,
    remove_missing: bool,
    preview: bool,
) -> Result<(), Failure> {
    let options = DeckImportOptions {
        remove_missing,
        limits: PackageLimits::DEFAULT,
    };
    let (store, done) = Store::open_and_deck_import(
        data_dir_check(data)?,
        package,
        &options,
        preview,
        Box::new(ClockSystem),
        Box::new(RandomSystem),
        client(),
    )?;
    if let Some(store) = &store {
        opened_report(store);
        index_rebuilt_report(store);
    }
    let mut out = String::new();
    match &done {
        DeckImportDone::Previewed(plan) => {
            out_line!(out, "preview of a deck import; nothing was written");
            deck_import_plan_text(&mut out, plan);
        }
        DeckImportDone::Nothing(plan) => {
            out_line!(
                out,
                "the package changes nothing in the collection; nothing was written"
            );
            deck_import_plan_text(&mut out, plan);
        }
        DeckImportDone::Imported(done) => {
            let snapshot = match done.imported.snapshot {
                SnapshotStored::New => "stored new",
                SnapshotStored::Existing => "identical to an earlier one; nothing stored",
                SnapshotStored::Replaced => "an earlier copy was damaged and has been replaced",
            };
            import_summary_text(
                &mut out,
                &done.imported.event,
                &done.imported.summary,
                snapshot,
            );
            if let Some(later) = &done.imported.not_in_force {
                out_line!(out, "  {later}");
            }
            deck_import_plan_text(&mut out, &done.plan);
            for handover in &done.handovers {
                out_line!(
                    out,
                    "handed over (event {}) a deck the import created",
                    handover.seq
                );
            }
        }
    }
    stdout_write(&out)
}

/// What a deck import does, or would do, for people.
fn deck_import_plan_text(out: &mut String, plan: &DeckImportPlan) {
    out_line!(
        out,
        "package {} (sha256 {})",
        plan.package_file_name,
        plan.package_sha256
    );
    match &plan.base_import_event_id {
        Some(base) => out_line!(out, "  merged into the collection of import {base}"),
        None => out_line!(
            out,
            "  the store has no import: merged into the package's own collection, emptied"
        ),
    }
    for deck in &plan.decks {
        let state = match (deck.deck_id, deck.created, deck.handed_over) {
            (None, _, _) => {
                "not in the collection and no card is added to it: not created".to_string()
            }
            (Some(id), true, _) => format!("created as deck {id}, and handed over to Shuhari"),
            (Some(id), false, true) => format!("deck {id}, handed over to Shuhari"),
            (Some(id), false, false) => format!(
                "deck {id}, not handed over: Shuhari does not schedule its cards until it is (`shuhari-cli handover --deck {id}`)"
            ),
        };
        out_line!(
            out,
            "  deck {} (package deck {}): {state}",
            deck.name,
            deck.package_deck_id
        );
    }
    for notetype in &plan.notetypes_added {
        match &notetype.package_name_unused {
            Some(name) => out_line!(
                out,
                "  note type added: {} ({}), renamed from {name}, which another note type has",
                notetype.name,
                notetype.id
            ),
            None => out_line!(
                out,
                "  note type added: {} ({})",
                notetype.name,
                notetype.id
            ),
        }
    }
    for notetype in &plan.notetypes_changed {
        out_line!(
            out,
            "  note type replaced by the package's: {} ({}), used by {} other cards of the collection",
            notetype.name,
            notetype.id,
            notetype.cards_other
        );
        if let Some(name) = &notetype.package_name_unused {
            out_line!(
                out,
                "    its name in the package, {name}, is another note type's: the collection's name is kept"
            );
        }
    }
    if plan.cards_support_changed > 0 {
        out_line!(
            out,
            "  {} other cards change between shown and not shown, because a note type was replaced",
            plan.cards_support_changed
        );
    }
    out_line!(
        out,
        "  notes: {} added, {} changed, {} removed",
        plan.notes_added,
        plan.notes_changed,
        plan.notes_removed
    );
    out_line!(
        out,
        "  cards: {} added, {} removed",
        plan.cards_added,
        plan.cards_removed
    );
    out_line!(out, "  media files added: {}", plan.media_added);
    if plan.revlog_not_imported > 0 {
        out_line!(
            out,
            "  the package's own {} review log rows are not imported",
            plan.revlog_not_imported
        );
    }
    if !plan.cards_missing.is_empty() {
        let fate = if plan.remove_missing {
            "removed"
        } else {
            "kept (--remove-missing removes them)"
        };
        out_line!(
            out,
            "  {} cards of these decks are not in this package; {fate}:",
            plan.cards_missing.len()
        );
        let (listed, more) = plan.cards_missing_listed();
        for card in listed {
            out_line!(out, "    anki:{} {}", card.card_id, card.question_short());
        }
        if more > 0 {
            out_line!(out, "    and {more} more");
        }
    }
}

/// The text of a file holding a password or a setup code, without one line break at its end; refused when empty.
fn secret_file_read(path: &Path, what: &str) -> Result<zeroize::Zeroizing<String>, Failure> {
    let text = zeroize::Zeroizing::new(std::fs::read_to_string(path).map_err(|error| {
        Failure::User(format!(
            "reading the {what} file {}: {error}",
            path.display()
        ))
    })?);
    protocol_password_from_file(&text)
        .map(zeroize::Zeroizing::new)
        .ok_or_else(|| Failure::User(format!("the {what} file {} is empty", path.display())))
}

fn sync_setup_run(
    data: &DataDir,
    server: &str,
    user: &str,
    password_file: &Path,
    setup_code_file: Option<&Path>,
) -> Result<(), Failure> {
    let password = secret_file_read(password_file, "password")?;
    let setup_code = setup_code_file
        .map(|path| secret_file_read(path, "setup code"))
        .transpose()?;
    // Checked before the store is created, so a mistyped URL or name leaves nothing behind.
    let server_url = sync_server_url_check(server)?;
    sync_user_check(user)?;
    // Said before anything is sent, so that it stands even if setting up then fails.
    if server_url_check(&server_url).is_ok_and(|url| url.unencrypted) {
        eprintln!("shuhari-cli: {UNENCRYPTED_TEXT}");
    }
    let store = store_open(data, StoreOpenMode::CreateIfMissing)?;
    let (config, joined) = account_join(
        &server_url,
        user,
        &password,
        setup_code.as_ref().map(|code| code.as_str()),
    )?;
    sync_config_write(store.paths(), &config)?;
    let done = match joined {
        AccountJoined::SetUp => "set the account up on the server, with this device as its first",
        AccountJoined::SignedIn => "signed in to the account",
        AccountJoined::SignedInCodeRefused => {
            "the setup code was not taken (it was used already, by another device or by an earlier attempt from this one), and the password signed in"
        }
    };
    stdout_write(&format!(
        "{done}; sync set up with {}; run `shuhari-cli sync` to sync\n",
        config.server_url
    ))
}

fn sync_password_run(data: &DataDir, new_password_file: &Path) -> Result<(), Failure> {
    let password = secret_file_read(new_password_file, "new password")?;
    let store = store_open(data, StoreOpenMode::Existing)?;
    let config = sync_config_read(store.paths())?;
    let changed = account_password_change(&config, &password)?;
    sync_config_write(store.paths(), &changed)?;
    stdout_write(
        "password changed; every other device stops syncing until it is set up again with the new password (`shuhari-cli sync-setup` without a setup code)\n",
    )
}

/// The warning for a server reached over plain HTTP on another machine.
const UNENCRYPTED_TEXT: &str = "warning: this connection is not encrypted: the server's address, your user name, what lets this device sign in, and when and how much it syncs are sent in the clear (the data itself is encrypted on the device); use an https:// address";

fn sync_run(data: &DataDir) -> Result<(), Failure> {
    let mut session = session_open(data, StoreOpenMode::Existing)?;
    let config = sync_config_read(session.store().paths())?;
    let mut remote = config.remote()?;
    // Said before anything is sent, so that it stands even if the round then fails.
    if remote.unencrypted() {
        eprintln!("shuhari-cli: {UNENCRYPTED_TEXT}");
    }
    let round = sync_round(&mut remote, &mut session).map_err(sync_failure)?;
    stdout_write(&sync_text(&round))?;
    match round.end {
        SyncEnd::Finished { media: Err(error) } => Err(sync_failure(error)),
        _ => Ok(()),
    }
}

/// A sync that failed, reported however it failed: what the server sent is outside this program, so even a failure the store calls a bug (a merge refused by the database, say) is said and not panicked on. A failed round leaves the store as it was.
fn sync_failure(error: SyncError) -> Failure {
    if error.is_bug() {
        Failure::User(format!(
            "sync stopped on an internal error, and the store is as it was: {error}"
        ))
    } else {
        Failure::from(error)
    }
}

/// What a sync round did, for people.
fn sync_text(round: &SyncRound) -> String {
    let mut out = String::new();
    let pushed = &round.pushed;
    out_line!(out, "server mailbox {}", pushed.mailbox_id);
    for warning in &pushed.warnings {
        match warning {
            // Said before the round, by `sync_run`.
            SyncWarning::Unencrypted => {}
            SyncWarning::ClockSkew {
                local_ms,
                server_ms,
            } => out_line!(
                out,
                "warning: this device's clock reads {}, the server's {} ({} apart); what is written here is put where this device's clock says",
                time_text(*local_ms),
                time_text(*server_ms),
                duration_text((local_ms - server_ms).unsigned_abs())
            ),
        }
    }
    let kinds = |files: &[FileRef]| {
        let count = |kind: FileKind| files.iter().filter(|file| file.kind == kind).count();
        format!(
            "{} snapshots, {} media manifests, {} media files",
            count(FileKind::Snapshot),
            count(FileKind::Manifest),
            count(FileKind::Media)
        )
    };
    out_line!(
        out,
        "uploaded {} files: {}",
        pushed.files.up.len(),
        kinds(&pushed.files.up)
    );
    for (file, size) in &pushed.files.too_large {
        out_line!(
            out,
            "not uploaded, larger than a server takes ({} bytes): {} {}",
            size,
            file.kind,
            file.name
        );
    }
    for (file, detail) in &pushed.files.damaged {
        out_line!(
            out,
            "warning: not uploaded, damaged on this device ({detail}): {} {}",
            file.kind,
            file.name
        );
    }
    for (file, detail) in &pushed.files.refused {
        out_line!(
            out,
            "warning: the server refused {} {}: {detail}",
            file.kind,
            file.name
        );
    }
    for file in &pushed.files.lacking {
        out_line!(
            out,
            "warning: {} {} is needed by an import but is neither here nor on the server; no store can use that import until one that has the file syncs",
            file.kind,
            file.name
        );
    }
    out_line!(out, "sent {} events", pushed.sent);
    let mut down = pushed.files.down.clone();
    down.extend(round.files_down.iter().cloned());
    out_line!(out, "fetched {} files: {}", down.len(), kinds(&down));
    let arrived: usize = round.merged.iter().map(|merged| merged.arrived.len()).sum();
    out_line!(
        out,
        "received {arrived} events new to this store, in {} batches",
        round.merged.len()
    );
    for stale in round
        .merged
        .iter()
        .flat_map(|merged| &merged.deck_imports_stale)
    {
        out_line!(out, "warning: {stale}");
    }
    // Passed over for good under this mailbox id: they are offered again only after the server starts again.
    if round.skipped_unreadable > 0 {
        out_line!(
            out,
            "warning: {} records on the server could not be read (damaged, or not written with this account's key) and were passed over",
            round.skipped_unreadable
        );
    }
    if round.skipped_newer > 0 {
        out_line!(
            out,
            "warning: {} records were written by a newer version of Shuhari and were passed over: update this device (it takes them in at its first sync after the server next starts)",
            round.skipped_newer
        );
    }
    match &round.end {
        SyncEnd::Interrupted => out_line!(
            out,
            "interrupted: a card is up; what was received is kept, and the next sync resumes"
        ),
        SyncEnd::Finished { media } => {
            out_line!(out, "finished: this store holds everything the server held");
            match media {
                Ok(media) => {
                    out_line!(
                        out,
                        "media: {} of {} media files here ({} fetched now)",
                        media.here,
                        media.wanted,
                        media.fetched
                    );
                    if !media.absent.is_empty() {
                        out_line!(
                            out,
                            "  {} not on the server; they come once a device that has them syncs, if one does",
                            media.absent.len()
                        );
                    }
                    if !media.damaged.is_empty() {
                        out_line!(
                            out,
                            "  {} damaged on this device (not of the size their manifest says), not counted here",
                            media.damaged.len()
                        );
                    }
                }
                Err(error) => out_line!(out, "media: fetching stopped: {error}"),
            }
        }
    }
    out
}

fn settings_text(settings: &Settings) -> String {
    let source = |event_id: &Option<String>| match event_id {
        Some(event_id) => format!("settings event {event_id}"),
        None => "the defaults".to_string(),
    };
    let values: Vec<String> = settings
        .values()
        .into_iter()
        .map(|(name, value)| format!("{name} {value}"))
        .collect();
    format!(
        "{} (the scheduler's from {}, the indicator's from {})",
        values.join(", "),
        source(&settings.scheduler_event_id),
        source(&settings.indicator_event_id)
    )
}

fn status_detail_text(out: &mut String, status: &SessionStatus) {
    match &status.media {
        None => out_line!(out, "media: none recorded for the latest import"),
        Some(media) => {
            out_line!(
                out,
                "media: {} files stored ({} bytes), {} names referenced, {} missing, {} entries skipped (manifest {})",
                media.present,
                media.present_bytes,
                media
                    .referenced
                    .map_or("an unrecorded number of".to_string(), |count| count
                        .to_string()),
                media.missing.len(),
                media.skipped.len(),
                media.manifest_sha256
            );
            for name in &media.missing {
                out_line!(out, "  missing: {name}");
            }
            for skipped in &media.skipped {
                out_line!(out, "  skipped: {} ({:?})", skipped.name, skipped.kind);
            }
        }
    }
    out_line!(out, "unsupported cards: {}", status.unsupported.len());
    let mut reasons: std::collections::BTreeMap<&str, Vec<i64>> = Default::default();
    for (card_id, reason) in &status.unsupported {
        reasons.entry(reason).or_default().push(*card_id);
    }
    for (reason, cards) in &reasons {
        out_line!(out, "  {} × {reason}", cards.len());
    }
    let kept = status
        .conflicts
        .iter()
        .filter(|conflict| conflict.kind == ConflictKind::Kept)
        .count();
    out_line!(
        out,
        "conflicts (Anki rows after a handover): {kept} graded, kept; {} other, left out of the model",
        status.conflicts.len() - kept
    );
    for conflict in &status.conflicts {
        out_line!(
            out,
            "  {} {}: row {} ({}), type {}, ease {}",
            match conflict.kind {
                ConflictKind::Kept => "kept",
                ConflictKind::Dropped => "dropped",
            },
            card_id_anki(conflict.row.cid),
            conflict.row.id,
            time_text(conflict.row.id),
            conflict.row.kind,
            conflict.row.ease
        );
    }
    let handed_over: Vec<_> = status
        .decks
        .iter()
        .filter(|deck| !deck.handovers.is_empty())
        .collect();
    out_line!(out, "decks handed over: {}", handed_over.len());
    for deck in handed_over {
        let first = &deck.handovers[0];
        let latest = &deck.handovers[deck.handovers.len() - 1];
        out_line!(
            out,
            "  {} {}: handed over {} (event {}){}; {}, {} scheduled by Shuhari",
            deck.deck.id,
            deck.deck.name_human(),
            time_text(first.time_ms),
            first.event_id,
            if deck.handovers.len() > 1 {
                format!(
                    ", suspensions refreshed {} (event {})",
                    time_text(latest.time_ms),
                    latest.event_id
                )
            } else {
                String::new()
            },
            cards_text(deck.cards as usize),
            deck.eligible
        );
    }
    out_line!(
        out,
        "cards that left a handed-over deck: {}",
        status.cards_left.len()
    );
    for left in &status.cards_left {
        out_line!(
            out,
            "  {} from deck {}: {}",
            card_id_anki(left.card_id),
            left.deck_id,
            match left.to {
                CardLeftTo::Deck(deck_id) => format!("now in deck {deck_id}"),
                CardLeftTo::Deleted => "deleted".to_string(),
            }
        );
    }
    for deck_id in &status.decks_missing {
        out_line!(
            out,
            "handed-over deck {deck_id} is no longer in the collection"
        );
    }
    out_line!(
        out,
        "reviews: {} ({} of them scripted, by review-once)",
        status.reviews,
        status.reviews_scripted
    );
    out_line!(
        out,
        "cards left out of scheduling (history unusable): {}",
        status.cards_excluded.len()
    );
    for problem in &status.cards_excluded {
        out_line!(
            out,
            "  {}: {}",
            card_id_anki(problem.card_id),
            problem.reason
        );
    }
    out_line!(
        out,
        "cards scheduled but left out of the indicator's reference rate (their value when due cannot be worked out): {}",
        status.cards_unreferenced.len()
    );
    for problem in &status.cards_unreferenced {
        out_line!(
            out,
            "  {}: {}",
            card_id_anki(problem.card_id),
            problem.reason
        );
    }
    out_line!(
        out,
        "review events left out of histories: {}",
        status.notices.len()
    );
    for notice in &status.notices {
        out_line!(out, "  event {}: {}", notice.event_id, notice.reason);
    }
    out_line!(
        out,
        "reviews marked as guesses (the model counts them as not recalled): {}",
        status.reviews_guessed
    );
    match &status.model {
        None => out_line!(out, "model: none (run fit or model-load)"),
        Some(model) => model_status_text(out, model, status.settings.recall_threshold),
    }
    refit_text(out, &status.refit);
    if let Some(efficiency) = &status.efficiency {
        efficiency_status_text(out, efficiency);
    }
    for unusable in &status.models_unusable {
        out_line!(
            out,
            "  model-fit event {} skipped: {}",
            unusable.event_id,
            unusable.reason
        );
    }
    out_line!(out, "settings: {}", settings_text(&status.settings));
    for unusable in &status.settings_unusable {
        out_line!(
            out,
            "  settings event {}: {}",
            unusable.event_id,
            unusable.reason
        );
    }
    if status.events_unknown > 0 {
        out_line!(
            out,
            "events of kinds this version does not know: {}",
            status.events_unknown
        );
    }
    for unreadable in &status.events_unreadable {
        out_line!(
            out,
            "unreadable event {} (kind {:?}): {}",
            unreadable.seq,
            unreadable.kind,
            unreadable.reason
        );
    }
}

/// A duration in the largest unit that keeps it readable.
fn duration_text(ms: u64) -> String {
    let minutes = ms as f64 / 60_000.0;
    if minutes < 60.0 {
        format!("{minutes:.0} minutes")
    } else if minutes < 24.0 * 60.0 {
        format!("{:.1} hours", minutes / 60.0)
    } else {
        format!("{:.1} days", ms as f64 / MODEL_DAY_MS as f64)
    }
}

/// When a made-up card falls below a threshold, in words.
fn crossing_text(crossing: ModelCrossing) -> String {
    match crossing {
        ModelCrossing::AlreadyBelow => "at once".to_string(),
        ModelCrossing::At { elapsed_ms } => format!("after {}", duration_text(elapsed_ms)),
        ModelCrossing::NotWithin { horizon_ms } => {
            format!("not within {}", duration_text(horizon_ms))
        }
    }
}

/// The two kinds of fit, by what they predict.
fn kind_text(kind: ModelFitKind) -> &'static str {
    match kind {
        ModelFitKind::RecallKeepsFalling => "long-range recall keeps falling",
        ModelFitKind::RecallLevelsOff => "long-range recall levels off",
    }
}

/// A loss and its difference from another, with enough digits that two close losses never read as one.
fn loss_against_text(loss: f64, other: f64) -> String {
    format!("{loss:.6} ({:+.2e} against {other:.6})", loss - other)
}

fn workload_text(workload: &ModelWorkload) -> String {
    format!(
        "{:.1} reviews a day over the next {MODEL_WORKLOAD_DAYS} days ({} with a history{}{}), assuming every review is passed: a figure for comparing models, not a forecast",
        workload.reviews_per_day,
        cards_text(workload.cards),
        if workload.cards_unusable > 0 {
            format!(
                "; {} left out, as this model gives them no memory state",
                workload.cards_unusable
            )
        } else {
            String::new()
        },
        if workload.cards_capped > 0 {
            format!(
                "; {} counted only up to the cap, as they come due again at once",
                workload.cards_capped
            )
        } else {
            String::new()
        }
    )
}

fn fingerprint_text(out: &mut String, fingerprint: &ModelFingerprint, threshold: f32) {
    out_line!(
        out,
        "  kind of fit: {}; recall {} after two passes {} apart {:.0}%",
        kind_text(fingerprint.kind),
        duration_text(MODEL_FINGERPRINT_RECALL_AFTER_MS as u64),
        duration_text(MODEL_FINGERPRINT_TWO_PASSES_GAP_MS as u64),
        100.0 * fingerprint.recall_after_two_passes
    );
    out_line!(
        out,
        "  a card passed on first sight comes due {} (recall threshold {threshold}); a mature card that lapses falls below {:.0}% {}",
        crossing_text(fingerprint.first_good_due),
        100.0 * MODEL_FINGERPRINT_LAPSE_THRESHOLD,
        crossing_text(fingerprint.lapse_due)
    );
    out_line!(
        out,
        "  projected workload: {}",
        workload_text(&fingerprint.workload)
    );
    out_line!(
        out,
        "  predictions months or years ahead cannot be confirmed by the review history: fits that match it about equally well disagree about them"
    );
}

/// What changes between two models, in words; empty for nothing worth pointing out.
fn change_text(change: &ModelChange) -> Vec<&'static str> {
    [
        (change.kind_changed, "it is the other kind of fit"),
        (
            change.workload_change_large,
            "the projected workload changes by more than a quarter",
        ),
        (
            change.first_good_due_change_large,
            "a card passed on first sight comes due more than twice as soon or as late",
        ),
    ]
    .into_iter()
    .filter_map(|(changed, text)| changed.then_some(text))
    .collect()
}

/// One comparison of another model with the model in use, as status shows it.
fn comparison_text(
    out: &mut String,
    what: &str,
    comparison: &Result<shuhari_core::session::SessionModelComparison, String>,
) {
    match comparison {
        Err(reason) => out_line!(out, "  {what}: cannot be compared: {reason}"),
        Ok(comparison) => {
            let changes = change_text(&comparison.change);
            out_line!(
                out,
                "  {what}: {}; its projected workload {:.1} reviews a day, a first-sight Good due {}{}",
                kind_text(comparison.fingerprint.kind),
                comparison.fingerprint.workload.reviews_per_day,
                crossing_text(comparison.fingerprint.first_good_due),
                if changes.is_empty() {
                    String::new()
                } else {
                    format!(". NOTE: {}", changes.join("; "))
                }
            );
        }
    }
}

/// The model in use: where it comes from, how it was chosen, what it has not seen, what it says, and how it compares with the model it replaced and the latest refit that kept it.
fn model_status_text(out: &mut String, model: &SessionModelStatus, threshold: f32) {
    let fit = &model.entry.payload;
    out_line!(
        out,
        "model: {} (event {}, {}), fsrs-rs {}, seed {}{}",
        match &fit.source {
            EventModelSource::Fit => "fitted".to_string(),
            EventModelSource::FrozenFile => format!(
                "frozen file {} condition {}",
                fit.frozen_path.as_deref().unwrap_or("?"),
                fit.frozen_condition.as_deref().unwrap_or("?")
            ),
            EventModelSource::Default => "the library's default parameters".to_string(),
            EventModelSource::Other(source) => format!("from {source:?}"),
        },
        model.entry.event_id,
        time_text(model.entry.time_ms),
        fit.fsrs_revision,
        fit.seed.map_or("none".to_string(), |seed| seed.to_string()),
        if fit.fallback {
            "; FALLBACK: the library's default parameters"
        } else {
            ""
        }
    );
    if let Some(reason) = &fit.frozen_added_after_analysis {
        out_line!(
            out,
            "  ADDED AFTER ANALYSIS: the frozen file was made after its snapshot had been analysed, so it is not a pre-registered check: {reason}"
        );
    }
    match (&fit.source, &fit.seeds_tried, fit.loss) {
        (EventModelSource::Default, _, _) => out_line!(
            out,
            "  nothing was trained: these are the library's parameters, not a fit to the reviews"
        ),
        (_, Some(seeds), Some(loss)) => out_line!(
            out,
            "  chosen from {} seeds tried{}: log loss {loss:.6} over {} training reviews",
            seeds.len(),
            match (&fit.source, &fit.chosen) {
                (EventModelSource::Fit, Some(EventModelFitChosen::FirstKind)) => {
                    " by a refit the app started by itself, as its first fit: the lowest loss of the kind whose recall keeps falling, not the lowest of all".to_string()
                }
                (EventModelSource::Fit, _) =>
                    format!(" by a refit {}", fit_request_text(fit.request.as_ref())),
                _ => String::new(),
            },
            fit.training_targets
                .map_or("an unrecorded number of".to_string(), |count| count
                    .to_string())
        ),
        _ => out_line!(
            out,
            "  how many seeds were tried, and the fit's loss, are not recorded"
        ),
    }
    out_line!(
        out,
        "  data cutoff {}; {} reviews since (stuck presses and guesses included)",
        fit.data_cutoff_ms.map_or("none".to_string(), time_text),
        model.reviews_after_cutoff
    );
    match &model.fingerprint {
        Ok(fingerprint) => fingerprint_text(out, fingerprint, threshold),
        Err(reason) => out_line!(out, "  no fingerprint: {reason}"),
    }
    if let Some(replaced) = &model.replaced {
        comparison_text(
            out,
            &format!(
                "it replaced event {} ({})",
                replaced.entry.event_id,
                time_text(replaced.entry.time_ms)
            ),
            &replaced.comparison,
        );
    }
    if let Some(kept) = &model.kept {
        let payload = &kept.entry.payload;
        let why = match &payload.kept_reason {
            Some(EventModelFitKeptReason::AutomaticKindGuard) => "lower by more than the margin, but its recall levels off and an automatic refit never replaces a model whose recall keeps falling with one that levels off".to_string(),
            Some(EventModelFitKeptReason::Other(word)) => format!("kept for a reason this version does not know ({word:?})"),
            None | Some(EventModelFitKeptReason::Margin) => format!(
                "not lower by more than {} for its kind or {} for the other",
                payload.margin_same_kind, payload.margin_other_kind
            ),
        };
        out_line!(
            out,
            "  a refit {} {} (event {}) kept it: the best of {} seeds (seed {}) scored {} on the same {} reviews, {why}",
            fit_request_text(payload.request.as_ref()),
            time_text(kept.entry.time_ms),
            kept.entry.event_id,
            payload.seeds_tried.len(),
            payload.best_seed,
            loss_against_text(payload.best_loss, payload.incumbent_loss),
            payload.training_targets
        );
        comparison_text(out, "that refit's best fit", &kept.comparison);
    }
}

/// Who asked for a fit, in words: absent, it was written before the field existed, when every fit was asked for.
fn fit_request_text(request: Option<&EventModelFitRequest>) -> String {
    match request {
        None | Some(EventModelFitRequest::Asked) => "asked for".to_string(),
        Some(EventModelFitRequest::Automatic) => "the app started by itself".to_string(),
        Some(EventModelFitRequest::Other(word)) => format!("asked for by {word:?}"),
    }
}

/// What `status` says of the rule for fitting the model automatically: the last fit attempt (or the model's load), the reviews it has not seen and the rows imports changed since, and whether the app would fit now.
fn refit_text(out: &mut String, refit: &SessionModelRefit) {
    match &refit.since {
        Some(since) => out_line!(
            out,
            "last {}: event {} ({}); since then {} reviews it has not seen, {} rows of Anki's history changed by imports",
            if since.fit {
                "fit attempt"
            } else {
                "model load, no fit attempt since"
            },
            since.event_id,
            time_text(since.time_ms),
            refit.reviews_since,
            refit.rows_changed_since
        ),
        None => out_line!(
            out,
            "no fit attempt yet; {} reviews to fit",
            refit.reviews_since
        ),
    }
    let after = refit.refit_after_reviews;
    out_line!(
        out,
        "automatic fit: {}",
        match refit.due {
            ModelRefitDue::First => "due: there is no fitted model (none, or the library's defaults), and enough history to fit; a first fit is made whatever refit_after_reviews says".to_string(),
            ModelRefitDue::Reviews => format!(
                "due: {} reviews not seen, at least {after}",
                refit.reviews_since
            ),
            ModelRefitDue::Imported => format!(
                "due: {} rows changed by imports, at least {after}",
                refit.rows_changed_since
            ),
            ModelRefitDue::NotDue =>
                format!("not due; at {after} reviews not seen or rows changed by imports"),
            ModelRefitDue::Off => "off (refit_after_reviews is 0)".to_string(),
            ModelRefitDue::TooLittle(why) => format!("none: too little history to fit, as {why}"),
        }
    );
}

/// What `status` says of the usefulness indicator: its reading for the scheduler's own choice now, to decide whether to start (against the setting's minimum), or why there is none.
fn status_indicator_text(out: &mut String, session: &mut Session) -> Result<(), Failure> {
    match session.peek(SchedulerAsk::Next, IndicatorMinimum::Setting) {
        Ok(outlook) => {
            let indicator = outlook.indicator.ok_or_else(|| {
                Failure::Bug(Error::Internal(
                    "the scheduler's own choice came with no indicator".to_string(),
                ))
            })?;
            indicator_text(out, &indicator);
        }
        // Nothing to schedule (no import or no model): status says why above.
        Err(Error::User(error)) => out_line!(out, "indicator: unavailable: {error}"),
        Err(error) => return Err(error.into()),
    }
    Ok(())
}

fn status_run(data: &DataDir) -> Result<(), Failure> {
    let mut session = session_open(data, StoreOpenMode::ReadOnly)?;
    let events = session.store().events()?;
    let mut out = String::new();
    let mut imports: Vec<(&EventRecord, EventImport)> = Vec::new();
    for event in &events {
        // Unreadable events are listed with the rest of what this version left out, below.
        if let Ok(EventBody::Import(import)) = event.body() {
            imports.push((event, import));
        }
    }
    let mut snapshots: Vec<&str> = imports
        .iter()
        .map(|(_, import)| import.snapshot_sha256.as_str())
        .collect();
    snapshots.sort();
    snapshots.dedup();
    out_line!(out, "events: {}", events.len());
    out_line!(out, "imports: {}", imports.len());
    out_line!(out, "snapshots: {}", snapshots.len());
    match imports.split_last() {
        None => {
            out_line!(out, "latest import: none");
        }
        Some(((event, import), earlier)) => {
            let first = !earlier
                .iter()
                .any(|(_, previous)| previous.snapshot_sha256 == import.snapshot_sha256);
            out.push_str("latest ");
            import_summary_text(
                &mut out,
                event,
                import,
                if first {
                    "first import of this snapshot"
                } else {
                    "identical to an earlier one"
                },
            );
        }
    }
    for stale in deck_imports_stale(&*session.store().ledger()?) {
        out_line!(out, "warning: {stale}");
    }
    let index_failure = match session.store().index().and_then(|index| index.counts()) {
        Ok(counts) => {
            index_rebuilt_report(session.store());
            out_line!(
                out,
                "index: cards {}, notes {}, decks {}, notetypes {}, revlog current {}, revlog vanished {}",
                counts.cards,
                counts.notes,
                counts.decks,
                counts.notetypes,
                counts.revlog_current,
                counts.revlog_vanished
            );
            for inconsistency in session.store().index_inconsistencies()? {
                out_line!(
                    out,
                    "inconsistent: event {} recorded {:?}, the snapshots give {:?}",
                    inconsistency.seq,
                    inconsistency.recorded,
                    inconsistency.recomputed
                );
            }
            status_detail_text(&mut out, &session.status()?);
            status_indicator_text(&mut out, &mut session)?;
            None
        }
        Err(error) => {
            let failure = Failure::from(error);
            out_line!(out, "index: unavailable");
            Some(failure)
        }
    };
    stdout_write(&out)?;
    match index_failure {
        None => Ok(()),
        Some(Failure::User(message)) => Err(Failure::User(format!(
            "the index is unavailable: {message}"
        ))),
        Some(bug) => Err(bug),
    }
}

fn export_events_run(data: &DataDir) -> Result<(), Failure> {
    let store = store_open(data, StoreOpenMode::ReadOnly)?;
    let events = store.events()?;
    events_print(&events)
}

fn events_print(events: &[EventRecord]) -> Result<(), Failure> {
    let mut out = Vec::new();
    event_export_jsonl(events, &mut out)?;
    let mut stdout = std::io::stdout().lock();
    stdout
        .write_all(&out)
        .and_then(|()| stdout.flush())
        .map_err(|error| Failure::from(Error::Output(error)))
}

fn decks_run(data: &DataDir) -> Result<(), Failure> {
    let mut session = session_open(data, StoreOpenMode::ReadOnly)?;
    let status = session.status()?;
    let mut out = String::new();
    for deck in &status.decks {
        out_line!(
            out,
            "{} {}{}: {} ({} suspended in Anki, {} unsupported); {}",
            deck.deck.id,
            deck.deck.name_human(),
            if deck.deck.kind == shuhari_core::anki_read::AnkiDeckKind::Filtered {
                " (filtered; its cards count in their home decks)"
            } else {
                ""
            },
            cards_text(deck.cards as usize),
            deck.suspended,
            deck.unsupported,
            match deck.handovers.first() {
                Some(handover) => format!(
                    "handed over {}, {} scheduled by Shuhari",
                    time_text(handover.time_ms),
                    deck.eligible
                ),
                None => "not handed over".to_string(),
            }
        );
    }
    stdout_write(&out)
}

fn handover_run(data: &DataDir, deck: i64) -> Result<(), Failure> {
    let mut session = session_open(data, StoreOpenMode::Existing)?;
    let refresh = session.store().ledger()?.handovers.contains_key(&deck);
    let written = session.deck_handover(deck)?;
    refresh_report(&written);
    let mut out = String::new();
    not_in_force_text(&mut out, &written.not_in_force);
    let event = written.event;
    let EventBody::DeckHandover(handover) = event.body()? else {
        return Err(Failure::Bug(Error::Internal(
            "a handover appended something else".to_string(),
        )));
    };
    let suspended = handover.cards.iter().filter(|card| card.suspended).count();
    stdout_write(&format!(
        "{} deck {} {} (event {}): {}, {suspended} of them suspended in Anki{}\n{out}",
        if refresh {
            "refreshed the suspensions of already handed-over"
        } else {
            "handed over"
        },
        handover.deck_id,
        handover.deck_name,
        event.event_id,
        cards_text(handover.cards.len()),
        if out.is_empty() {
            " and so not scheduled"
        } else {
            " when written; it does not decide which are scheduled:"
        }
    ))
}

fn settings_run(data: &DataDir, change: &SettingsChange) -> Result<(), Failure> {
    if change.is_empty() {
        let mut session = session_open(data, StoreOpenMode::ReadOnly)?;
        let settings = session.settings()?;
        return stdout_write(&format!("settings: {}\n", settings_text(&settings)));
    }
    let mut session = session_open(data, StoreOpenMode::Existing)?;
    let written = session.settings_set(change)?;
    refresh_report(&written);
    let settings = session.settings()?;
    let mut out = String::new();
    settings_written_text(&mut out, &written, &settings);
    stdout_write(&out)
}

/// The settings written and those in force after: one line when the written are in force; otherwise what was written, which parts are not in force and why, and what is.
fn settings_written_text(out: &mut String, written: &SessionWritten, settings: &Settings) {
    if written.not_in_force.is_empty() {
        out_line!(out, "settings now: {}", settings_text(settings));
        return;
    }
    out_line!(
        out,
        "settings written as event {}, not all in force:",
        written.event.event_id
    );
    not_in_force_text(out, &written.not_in_force);
    out_line!(out, "settings in force: {}", settings_text(settings));
}

/// For each part of what is in force a written event did not become, that and what is in force instead.
fn not_in_force_text(out: &mut String, not_in_force: &[EventNotInForce]) {
    for part in not_in_force {
        out_line!(out, "  {part}");
    }
}

/// Reports on stderr that an event was written but the session's in-memory state could not follow.
fn refresh_report(written: &SessionWritten) {
    if let Some(problem) = &written.refresh_problem {
        eprintln!(
            "note: event {} was written; {problem}",
            written.event.event_id
        );
    }
}

/// A model written: in use, or, when another held one stays in use, written and not in use, with why.
fn model_written_print(written: &SessionWritten) -> Result<(), Failure> {
    let mut out = String::new();
    model_written_text(&mut out, written)?;
    stdout_write(&out)
}

fn model_written_text(out: &mut String, written: &SessionWritten) -> Result<(), Failure> {
    let heading = if written.not_in_force.is_empty() {
        "model in use"
    } else {
        "model written, not in use"
    };
    model_text(out, &written.event, heading)?;
    not_in_force_text(out, &written.not_in_force);
    Ok(())
}

fn model_text(out: &mut String, event: &EventRecord, heading: &str) -> Result<(), Failure> {
    let EventBody::ModelFit(fit) = event.body()? else {
        return Err(Failure::Bug(Error::Internal(
            "a model step appended something else".to_string(),
        )));
    };
    out_line!(
        out,
        "{heading}: event {} ({}), seed {}, training targets {}, instances {}, data cutoff {}{}",
        event.event_id,
        fit.source.as_str(),
        fit.seed.map_or("none".to_string(), |seed| seed.to_string()),
        fit.training_targets
            .map_or("not recorded".to_string(), |count| count.to_string()),
        fit.training_instances
            .map_or("not recorded".to_string(), |count| count.to_string()),
        fit.data_cutoff_ms.map_or("none".to_string(), time_text),
        if fit.fallback {
            "; FALLBACK: too little data, the library's default parameters"
        } else {
            ""
        }
    );
    out_line!(
        out,
        "parameters: {}",
        fit.parameters
            .iter()
            .map(|value| value.to_string())
            .collect::<Vec<_>>()
            .join(", ")
    );
    Ok(())
}

fn model_load_run(data: &DataDir, frozen: &Path) -> Result<(), Failure> {
    let mut session = session_open(data, StoreOpenMode::Existing)?;
    let written = session.model_load_frozen(frozen)?;
    refresh_report(&written);
    model_written_print(&written)
}

fn model_default_run(data: &DataDir) -> Result<(), Failure> {
    let mut session = session_open(data, StoreOpenMode::Existing)?;
    let written = session.model_default()?;
    refresh_report(&written);
    model_written_print(&written)
}

/// What follows a command that changes the model or the settings: the efficiency table built for those in use (`efficiency_follow`), when there is a model.
fn efficiency_follow_run(data: &DataDir) -> Result<(), Failure> {
    let mut session = session_open(data, StoreOpenMode::Existing)?;
    if session.status()?.model.is_none() {
        return Ok(());
    }
    efficiency_follow(&mut session)
}

/// After a change of model or settings: builds the efficiency table for those in use when it is missing, stale or unreadable, saying so first, as it takes seconds; says why when none can be built.
fn efficiency_follow(session: &mut Session) -> Result<(), Failure> {
    let efficiency = session.efficiency_status()?;
    match &efficiency.status {
        EfficiencyStatus::Ready { .. } => Ok(()),
        EfficiencyStatus::NotReady(EfficiencyNotReady::Unsupported { reason }) => {
            eprintln!("no efficiency table for these settings: {reason}");
            Ok(())
        }
        EfficiencyStatus::NotReady(not_ready) => {
            eprintln!(
                "building the efficiency table for the model and settings in use, as {}; this takes some seconds",
                match not_ready {
                    EfficiencyNotReady::Absent => "there is none".to_string(),
                    other => efficiency_not_ready_text(other),
                }
            );
            efficiency_build_report(session)
        }
    }
}

/// Builds the efficiency table for the model and settings in use on every processor, and reports where it stands.
fn efficiency_build_report(session: &mut Session) -> Result<(), Failure> {
    let threads = std::thread::available_parallelism()
        .map_err(|error| Failure::Bug(Error::Internal(format!("counting processors: {error}"))))?;
    let started = std::time::Instant::now();
    let efficiency = session.efficiency_build(threads)?;
    eprintln!(
        "efficiency table built in {:.2} s on {threads} threads",
        started.elapsed().as_secs_f64()
    );
    let mut out = String::new();
    efficiency_status_text(&mut out, &efficiency);
    stdout_write(&out)
}

fn fit_run(data: &DataDir, seeds: u64) -> Result<(), Failure> {
    let mut session = session_open(data, StoreOpenMode::Existing)?;
    let available = std::thread::available_parallelism()
        .map_err(|error| Failure::Bug(Error::Internal(format!("counting processors: {error}"))))?;
    let threads = model_fit_threads(available);
    let seeds = model_fit_seeds(seeds).map_err(|error| Failure::User(error.to_string()))?;
    let started = std::time::Instant::now();
    let fitted = session.model_fit(&seeds, threads)?;
    eprintln!(
        "fit took {:.2} s on up to {threads} threads",
        started.elapsed().as_secs_f64()
    );
    for problem in &fitted.cards_excluded {
        eprintln!(
            "left out of the fit: {}: {}",
            card_id_anki(problem.card_id),
            problem.reason
        );
    }
    let mut out = String::new();
    fit_outcome_text(&mut out, &fitted)?;
    stdout_write(&out)?;
    if fitted.adopted {
        model_written_print(&fitted.written)?;
    }
    refresh_report(&fitted.written);
    let status = session.status()?;
    let mut out = String::new();
    match &status.model {
        Some(model) => model_status_text(&mut out, model, status.settings.recall_threshold),
        None => {
            return Err(Failure::Bug(Error::Internal(
                "a fit left no model in use".to_string(),
            )));
        }
    }
    stdout_write(&out)
}

/// A fit that beat the model it was weighed against and is recorded, but is not in use: another held model sorts after it.
fn fit_not_in_use_text(
    out: &mut String,
    seed: Option<u64>,
    written: &SessionWritten,
    loss_shown: &str,
    kind: &str,
) {
    out_line!(
        out,
        "seed {} beat the model it was weighed against and is recorded as event {} (log loss {loss_shown}, {kind}), but is not in use:",
        seed.map_or("?".to_string(), |seed| seed.to_string()),
        written.event.event_id
    );
    not_in_force_text(out, &written.not_in_force);
}

/// Every seed's outcome, the best fit, what it was weighed against and by which margin, and what changes.
fn fit_outcome_text(out: &mut String, fitted: &SessionFitted) -> Result<(), Failure> {
    let tried = fitted.best.tried();
    let mut ranked: Vec<_> = tried
        .iter()
        .filter_map(|seed| seed.trained().map(|trained| (trained, seed.seed)))
        .collect();
    ranked.sort_by(|(a, x), (b, y)| a.loss.total_cmp(&b.loss).then(x.cmp(y)));
    let fell_back: Vec<String> = tried
        .iter()
        .filter(|seed| seed.outcome == ModelSeedOutcome::FellBack)
        .map(|seed| seed.seed.to_string())
        .collect();
    let failed: Vec<String> = tried
        .iter()
        .filter_map(|seed| match &seed.outcome {
            ModelSeedOutcome::Failed { reason } => Some(format!("seed {}: {reason}", seed.seed)),
            _ => None,
        })
        .collect();
    out_line!(
        out,
        "seeds: {} tried, {} trained, {} fell back to the library's defaults{}, {} failed",
        tried.len(),
        ranked.len(),
        fell_back.len(),
        if fell_back.is_empty() {
            String::new()
        } else {
            format!(" ({})", fell_back.join(", "))
        },
        failed.len()
    );
    for failure in &failed {
        out_line!(out, "  failed, left out: {failure}");
    }
    out_line!(
        out,
        "losses, best first: {}",
        ranked
            .iter()
            .map(|(trained, seed)| format!(
                "seed {seed} {:.6} ({})",
                trained.loss,
                match trained.kind {
                    ModelFitKind::RecallKeepsFalling => "falling",
                    ModelFitKind::RecallLevelsOff => "levels off",
                }
            ))
            .collect::<Vec<_>>()
            .join(", ")
    );
    match &fitted.incumbent {
        None => out_line!(out, "no model was in use: the lowest loss is adopted"),
        Some(incumbent) => match &incumbent.score {
            Ok(score) => out_line!(
                out,
                "model in use before: event {}, log loss {:.6} on the same reviews, {}; a fit replaces it only if lower by more than {MODEL_FIT_MARGIN_SAME_KIND} (same kind) or {MODEL_FIT_MARGIN_OTHER_KIND} (the other kind)",
                incumbent.event_id,
                score.loss,
                kind_text(score.kind)
            ),
            Err(reason) => out_line!(
                out,
                "model in use before: event {}, which cannot be scored on these reviews, so it was no candidate and the lowest loss is adopted: {reason}",
                incumbent.event_id
            ),
        },
    }
    let fit = &fitted.fingerprint_fit;
    let score = fitted
        .incumbent
        .as_ref()
        .and_then(|incumbent| incumbent.score.as_ref().ok());
    let (seed, loss) = match fitted.written.event.body()? {
        EventBody::ModelFit(event) => (event.seed, event.loss),
        EventBody::ModelFitKept(event) => (Some(event.best_seed), Some(event.best_loss)),
        _ => {
            return Err(Failure::Bug(Error::Internal(
                "a fit wrote neither a model nor a kept refit".to_string(),
            )));
        }
    };
    let loss_shown = match (loss, score) {
        (Some(loss), Some(score)) => loss_against_text(loss, score.loss),
        (Some(loss), None) => format!("{loss:.6}"),
        _ => "unknown".to_string(),
    };
    if fitted.adopted && fitted.written.not_in_force.is_empty() {
        out_line!(
            out,
            "adopted seed {} as the model in use (event {}): log loss {loss_shown}, {}",
            seed.map_or("?".to_string(), |seed| seed.to_string()),
            fitted.written.event.event_id,
            kind_text(fit.kind)
        );
    } else if fitted.adopted {
        fit_not_in_use_text(out, seed, &fitted.written, &loss_shown, kind_text(fit.kind));
    } else {
        out_line!(
            out,
            "kept the model in use: the best fit, seed {} with log loss {loss_shown}, {}, is not lower by the margin for its kind; the attempt is recorded as event {}",
            seed.map_or("?".to_string(), |seed| seed.to_string()),
            kind_text(fit.kind),
            fitted.written.event.event_id
        );
    }
    let label = if fitted.adopted && fitted.written.not_in_force.is_empty() {
        "the new model"
    } else if fitted.adopted {
        "the fit written"
    } else {
        "the best fit"
    };
    match &fitted.fingerprint_in_use {
        Some(Ok(before)) => out_line!(
            out,
            "projected reviews a day over the next {MODEL_WORKLOAD_DAYS} days, assuming every review is passed (for comparing models, not a forecast): {:.1} under the model in use before, {:.1} under {label}; a first-sight Good due {} before, {} under {label}",
            before.workload.reviews_per_day,
            fit.workload.reviews_per_day,
            crossing_text(before.first_good_due),
            crossing_text(fit.first_good_due)
        ),
        Some(Err(reason)) => out_line!(out, "the model in use before has no fingerprint: {reason}"),
        None => out_line!(
            out,
            "projected workload under {label}: {}",
            workload_text(&fit.workload)
        ),
    }
    if let Some(change) = &fitted.change {
        let changes = change_text(change);
        if !changes.is_empty() {
            out_line!(
                out,
                "NOTE: compared with the model in use before, {label}: {}",
                changes.join("; ")
            );
        }
    }
    Ok(())
}

/// A reason as the log words it.
fn reason_text(offer: &SchedulerOffer) -> String {
    EventSchedulerReason::from(offer.reason())
        .as_str()
        .to_string()
}

/// A card on offer: why, and what it is ranked by.
fn offer_text(offer: &SchedulerOffer) -> String {
    let reason = reason_text(offer);
    match *offer {
        SchedulerOffer::LapseReturn {
            predicted_recall,
            failed_ms,
        } => format!(
            "{reason}, predicted recall {predicted_recall:.4}, failed {}",
            time_text(failed_ms)
        ),
        SchedulerOffer::Learning {
            predicted_recall,
            due_ms,
        }
        | SchedulerOffer::LearningConfirm {
            predicted_recall,
            due_ms,
        }
        | SchedulerOffer::LearningFollowup {
            predicted_recall,
            due_ms,
        } => format!(
            "{reason}, predicted recall {predicted_recall:.4}, its time came {}",
            time_text(due_ms)
        ),
        SchedulerOffer::Due { predicted_recall } => {
            format!("{reason}, predicted recall {predicted_recall:.4}")
        }
        SchedulerOffer::New { order } => format!("{reason}, order {order}"),
        SchedulerOffer::Early {
            predicted_recall,
            efficiency,
        } => format!(
            "{reason}, predicted recall {predicted_recall:.4}, efficiency {} (the model's estimate)",
            percent_text(efficiency)
        ),
        SchedulerOffer::EarlyGuessable {
            predicted_recall,
            due_at_ms,
            efficiency,
        } => format!(
            "{reason}, predicted recall {predicted_recall:.4}, due {}{}",
            due_at_ms.map_or("never".to_string(), time_text),
            efficiency.map_or(String::new(), |efficiency| format!(
                ", efficiency {} (the model's estimate)",
                percent_text(efficiency)
            ))
        ),
        SchedulerOffer::EarlyUnestimated {
            predicted_recall,
            due_at_ms,
        } => format!(
            "{reason}, predicted recall {predicted_recall:.4}, due {}",
            due_at_ms.map_or("never".to_string(), time_text)
        ),
    }
}

fn wait_text(wait: SchedulerWait) -> String {
    match wait {
        SchedulerWait::LapseReturn { showings_since, .. } => format!(
            "lapse return ({showings_since} of {SCHEDULER_LAPSE_RETURN_SHOWINGS} other showings since)"
        ),
        SchedulerWait::Learning => "learning, inside its re-show gap".to_string(),
        SchedulerWait::LearningConfirm { recalled_ms } => {
            format!(
                "learning, its confirmation to come (recalled {})",
                time_text(recalled_ms)
            )
        }
        SchedulerWait::LearningHold { confirmed_ms } => format!(
            "held for {} after its confirmation at {}, then its follow-up",
            duration_text(SCHEDULER_LEARNING_HOLD_MS.unsigned_abs()),
            time_text(confirmed_ms)
        ),
        SchedulerWait::Intake => "new, no room left in the day's target".to_string(),
        SchedulerWait::ReshowGap => "re-show gap".to_string(),
        SchedulerWait::RecallHigh => {
            format!("not due, predicted recall not yet below {SCHEDULER_AHEAD_RECALL_MAX}")
        }
    }
}

fn lapse_returns_text(returns: &SchedulerLapseReturns) -> String {
    match returns.first_at_ms {
        None => "none".to_string(),
        Some(first_at_ms) => format!(
            "{}, the first on offer {}",
            returns.pending,
            time_text(first_at_ms)
        ),
    }
}

fn learners_text(learners: &SchedulerLearners) -> String {
    match learners.first_at_ms {
        None => "none".to_string(),
        Some(first_at_ms) => format!(
            "{} on offer, {} waiting, the first on offer {}",
            learners.on_offer,
            learners.waiting,
            time_text(first_at_ms)
        ),
    }
}

fn intake_text(intake: &SchedulerIntakeState) -> String {
    format!(
        "{:.2} minutes studied in the last 24 hours (scripted reviews left out); {:.2} of them toward the daily target of {} minutes (showings of cards not yet due are not), and {:.2} still to come for {} in their first day; new cards {}",
        intake.study_minutes,
        intake.study_counted_minutes,
        intake.target_minutes,
        intake.learning_minutes,
        cards_text(intake.learning_cards),
        if intake.admitted {
            "admitted".to_string()
        } else {
            format!(
                "held back until {}",
                intake
                    .admits_at_ms
                    .map_or("never, with this target".to_string(), time_text)
            )
        }
    )
}

/// What a new card of a deck costs on its first day, and what that rests on, in first days (learning runs; a card reset in Anki has one per run): those that ended, at their mean, and those still going on, at their mean so far (the shrunk figure counts each of these with the rest its phase still costs).
fn first_day_text(cost: &DeckCost) -> String {
    if cost.runs == 0 {
        return format!(
            "first day {SCHEDULER_NEW_CARD_FIRST_DAY_MINUTES} min per new card, the collection's figure, until some of its cards are studied"
        );
    }
    let mean = |ms: i64, runs: u64| ms as f64 / runs as f64 / 60_000.0;
    let going = cost.runs - cost.runs_ended;
    let mut parts = Vec::new();
    if cost.runs_ended > 0 {
        parts.push(format!(
            "{} finished at {:.2} min on average",
            cost.runs_ended,
            mean(cost.ended_ms, cost.runs_ended)
        ));
    }
    if going > 0 {
        parts.push(format!(
            "{going} under way at {:.2} min so far",
            mean(cost.going_ms, going)
        ));
    }
    format!(
        "first day about {:.2} min per new card ({}{} {}: {})",
        cost.minutes(),
        if cost.rough() {
            "rough, from "
        } else {
            "from "
        },
        cost.runs,
        if cost.runs == 1 {
            "first day"
        } else {
            "first days"
        },
        parts.join(", ")
    )
}

/// What the target leaves for new cards' first days, or how far past it the study and the rests are.
fn room_text(room_ms: i64) -> String {
    let minutes = room_ms.unsigned_abs() as f64 / 60_000.0;
    if room_ms < 0 {
        format!("over the target by {minutes:.2} minutes")
    } else {
        format!("in {minutes:.2} minutes left of the target")
    }
}

/// A first day's minutes as the wording gives them, about: two decimals below a minute, one above.
fn first_day_minutes_text(minutes: f64) -> String {
    if minutes < 1.0 {
        format!("{minutes:.2} minutes")
    } else {
        format!("{minutes:.1} minutes")
    }
}

/// Why a deck's new cards are held by their own first day's cost, as its line says.
fn deck_held_text(held: &IndicatorDeckHeld) -> String {
    match *held {
        IndicatorDeckHeld::Room {
            first_day_minutes,
            room_minutes,
        } => format!(
            "new cards held: a first day costs about {}, more than the {} left of today's target",
            first_day_minutes_text(first_day_minutes),
            first_day_minutes_text(room_minutes)
        ),
        IndicatorDeckHeld::Target {
            first_day_minutes, ..
        } => format!(
            "new cards held: a first day costs about {}, more than the whole daily target; use New card to take one",
            first_day_minutes_text(first_day_minutes)
        ),
    }
}

/// A count of cards, singular for one.
fn cards_text(cards: usize) -> String {
    if cards == 1 {
        "1 card".to_string()
    } else {
        format!("{cards} cards")
    }
}

/// At most this many decimals more than asked are added to keep a figure on its side of a limit (`figure_beside`).
const FIGURE_EXTRA_DECIMALS_MAX: usize = 3;

/// `value` to `places` decimals, a half rounded up: `value` times ten to the `places` is rounded to the nearest whole number, half away from zero, in floating point. The front end's `figureFixed` is the same rule for the figures shown, which are never negative (it rounds a negative half towards zero), so both print the same figure.
fn figure_fixed(value: f64, places: usize) -> String {
    let scale = 10f64.powi(places as i32);
    let rounded = (value * scale).round() / scale;
    format!("{rounded:.places$}")
}

/// `value` to `decimals` places, for showing beside the limits it is read against: never on another side of a limit than it lies, so 1.95 beside a minimum of 2 reads 1.95, not 2.0. A decimal is added while rounding would put it across or onto a limit; past `FIGURE_EXTRA_DECIMALS_MAX` more, it is rounded towards its side of the nearest such limit.
fn figure_beside(value: f64, decimals: usize, limits: &[f64]) -> String {
    let honest = |text: &str| {
        let shown: f64 = text.parse().expect("a formatted number parses");
        limits
            .iter()
            .all(|limit| shown.partial_cmp(limit) == value.partial_cmp(limit))
    };
    for places in decimals..=decimals + FIGURE_EXTRA_DECIMALS_MAX {
        let text = figure_fixed(value, places);
        if honest(&text) {
            return text;
        }
    }
    let places = decimals + FIGURE_EXTRA_DECIMALS_MAX;
    let scale = 10f64.powi(places as i32);
    let nearest = limits
        .iter()
        .copied()
        .filter(|&limit| limit != value)
        .min_by(|a, b| (a - value).abs().total_cmp(&(b - value).abs()));
    let rounded = match nearest {
        Some(limit) if value < limit => (value * scale).floor() / scale,
        Some(_) => (value * scale).ceil() / scale,
        None => value,
    };
    format!("{rounded:.places$}")
}

/// What is on offer now and when the next card not yet on offer comes, from the indicator's count and its next time: the one wording of it, so that the time is never read as that of the cards already on offer.
/// What is on offer: the cards due, returning or new, and those not yet due, counted apart; and when the next card not on offer comes on offer.
fn indicator_offer_text(on_offer: usize, not_due: usize, next_on_offer_ms: Option<i64>) -> String {
    let now = match (on_offer, not_due) {
        (0, 0) => "nothing now".to_string(),
        (cards, 0) => format!("{} due, returning or new now", cards_text(cards)),
        (0, not_due) => format!("{} not yet due now, nothing else", cards_text(not_due)),
        (cards, not_due) => format!(
            "{} due, returning or new and {} not yet due now",
            cards_text(cards),
            cards_text(not_due)
        ),
    };
    match next_on_offer_ms {
        Some(at_ms) => format!(
            "{now}; the next card not yet on offer comes {}",
            time_text(at_ms)
        ),
        None => format!("{now}; no other reviewed card is waiting for a time to come on offer"),
    }
}

/// An efficiency as a percentage of a review at the threshold.
fn percent_text(efficiency: f64) -> String {
    format!("{:.0}%", 100.0 * efficiency)
}

/// Minutes beside none and the limit they are read against (`figure_beside`), so that work there is never reads as none or across the limit; singular for exactly one shown.
fn minutes_beside_text(minutes: f64, limit: f64) -> String {
    let shown = figure_beside(minutes, 1, &[0.0, limit]);
    let unit = if shown.parse::<f64>() == Ok(1.0) {
        "minute"
    } else {
        "minutes"
    };
    format!("{shown} {unit}")
}

/// An efficiency cut-off as a percentage, with as many decimals as it takes (up to three) to say it exactly, and otherwise cut down, never rounded up past its value: 0.9 is 90%, 0.895 is 89.5%. The front end's `cutoffPercentText` is the same rule.
fn cutoff_percent_text(cutoff: f64) -> String {
    let percent = 100.0 * cutoff;
    for places in 0..=2 {
        let text = figure_fixed(percent, places);
        if (text.parse::<f64>().expect("a formatted number parses") - percent).abs() < 1e-9 {
            return format!("{text}%");
        }
    }
    format!("{:.3}%", (percent * 1000.0).floor() / 1000.0)
}

/// What an efficiency cut-off means, in plain words.
fn worth_text(cutoff: f64) -> String {
    format!(
        "worth at least {} of a normal review",
        cutoff_percent_text(cutoff)
    )
}

/// A whole number of minutes, or not, as the setting is written, with its unit.
fn minimum_text(minutes: f64) -> String {
    format!(
        "{minutes} {}",
        if minutes == 1.0 { "minute" } else { "minutes" }
    )
}

/// Why new cards come by themselves no more: the one wording of each state of the intake that holds them back, which Home's line on the intake shares.
fn intake_held_text(held: &IndicatorReasonNew) -> Option<String> {
    match *held {
        IndicatorReasonNew::TargetZero => Some("your daily target is 0".to_string()),
        IndicatorReasonNew::TooDear {
            first_day_minutes,
            target_minutes,
        } => Some(format!(
            "a new card's first day costs about {}, more than your whole daily target of {}",
            first_day_minutes_text(first_day_minutes),
            minimum_text(target_minutes)
        )),
        IndicatorReasonNew::TargetUsed {
            admits_at_ms: Some(at_ms),
        } => Some(format!("today's target is used until {}", time_text(at_ms))),
        IndicatorReasonNew::TargetUsed { admits_at_ms: None } => {
            Some("today's target leaves no room for one".to_string())
        }
        IndicatorReasonNew::NoneUnseen | IndicatorReasonNew::Short { .. } => None,
    }
}

/// The sentence on new cards below a good time: why they do not make one.
fn indicator_reason_new_text(
    new: &IndicatorReasonNew,
    minimum: IndicatorMinimum,
    minimum_minutes: f64,
) -> String {
    if let Some(held) = intake_held_text(new) {
        return format!("No new cards come by themselves: {held}.");
    }
    match (*new, minimum) {
        (IndicatorReasonNew::Short { minutes: 0.0 }, _) => {
            "No new card fits today's target.".to_string()
        }
        (IndicatorReasonNew::Short { minutes }, IndicatorMinimum::Setting) => format!(
            "New cards that fit today's target come to only {}, short of your {minimum_minutes}-minute minimum.",
            minutes_beside_text(minutes, minimum_minutes)
        ),
        (IndicatorReasonNew::Short { minutes }, IndicatorMinimum::Zero) => format!(
            "New cards that fit today's target come to {}.",
            minutes_beside_text(minutes, minimum_minutes)
        ),
        (IndicatorReasonNew::NoneUnseen, _) => {
            "No new cards: no unseen card is on offer.".to_string()
        }
        (
            IndicatorReasonNew::TargetZero
            | IndicatorReasonNew::TooDear { .. }
            | IndicatorReasonNew::TargetUsed { .. },
            _,
        ) => {
            unreachable!("held back by the intake, said above")
        }
    }
}

/// The sentence on the guessable kind left out at `short_cutoff`, and the level counting it would give, when higher; nothing when none is left out.
fn indicator_reason_guessable_text(
    guessable: Option<IndicatorReasonGuessable>,
    short_cutoff: f64,
) -> Option<String> {
    let guessable = guessable?;
    let left_out = format!(
        "Not counted: {} of early reviews {} on cards that could be answered by guessing their deck's common answer",
        minutes_beside_text(guessable.minutes, 0.0),
        worth_text(short_cutoff)
    );
    Some(match guessable.raise {
        None => format!("{left_out}."),
        Some(raise) if raise.cutoff == short_cutoff => format!(
            "{left_out}; with them this would be \"{}\".",
            level_text(raise.level)
        ),
        Some(raise) => format!(
            "{left_out}; {} of them are worth at least {}, and with those this would be \"{}\".",
            minutes_beside_text(raise.minutes, 0.0),
            cutoff_percent_text(raise.cutoff),
            level_text(raise.level)
        ),
    })
}

/// The early work below a good time: what the cut-off carrying the level brings the due work to (`reached`, for 3 and 2), and what the cut-off above it does (`short`).
fn indicator_reason_early_text(
    reached: Option<&IndicatorReasonSum>,
    short: &IndicatorReasonSum,
    minimum_minutes: f64,
) -> String {
    let at = |minutes| minutes_beside_text(minutes, minimum_minutes);
    let due = short.due_minutes > 0.0;
    match reached {
        Some(reached) => {
            let reached_text = format!(
                "Early reviews {} {} {}",
                worth_text(reached.cutoff),
                if due { "bring it to" } else { "come to" },
                at(reached.total_minutes)
            );
            let cutoff = cutoff_percent_text(short.cutoff);
            let short_text = match (short.early_minutes == 0.0, due) {
                (true, true) => format!("at {cutoff} it stays at {}", at(short.due_minutes)),
                (true, false) => format!("at {cutoff} none count"),
                (false, true) => {
                    format!("at {cutoff} it comes only to {}", at(short.total_minutes))
                }
                (false, false) => {
                    format!("at {cutoff} they come only to {}", at(short.total_minutes))
                }
            };
            format!("{reached_text}; {short_text}.")
        }
        None if short.early_minutes == 0.0 => {
            format!("No early review {} counts.", worth_text(short.cutoff))
        }
        None => format!(
            "Early reviews {} {} {}.",
            worth_text(short.cutoff),
            if due {
                "bring it only to"
            } else {
                "come only to"
            },
            at(short.total_minutes)
        ),
    }
}

/// Why the level is what it is, and what kept it from the next one up. Below a good time, a sentence each: the due work against the minimum; the early work; the guessable kind left out, when there is any; new cards.
fn indicator_reason_text(reason: &IndicatorReason) -> String {
    let below = |minimum: IndicatorMinimum,
                 minimum_minutes: f64,
                 short: &IndicatorReasonSum,
                 early: Option<String>,
                 guessable: Option<IndicatorReasonGuessable>,
                 new: &IndicatorReasonNew| {
        let due = match minimum {
            IndicatorMinimum::Zero => "No due work is left.".to_string(),
            IndicatorMinimum::Setting if short.due_minutes == 0.0 => format!(
                "No due work is waiting; your minimum is {}.",
                minimum_text(minimum_minutes)
            ),
            IndicatorMinimum::Setting => format!(
                "Only {} of due work is waiting; your minimum is {}.",
                minutes_beside_text(short.due_minutes, minimum_minutes),
                minimum_text(minimum_minutes)
            ),
        };
        [
            Some(due),
            early,
            indicator_reason_guessable_text(guessable, short.cutoff),
            Some(indicator_reason_new_text(new, minimum, minimum_minutes)),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<String>>()
        .join(" ")
    };
    match *reason {
        IndicatorReason::WorkNow {
            urgent,
            urgent_minutes,
            urgent_minutes_min,
            over_maximum,
            due_minutes,
            maximum_minutes,
        } => {
            let urgent_text = format!(
                "{} of due work is urgent",
                minutes_beside_text(urgent_minutes, urgent_minutes_min)
            );
            let due = minutes_beside_text(due_minutes, maximum_minutes);
            let over = format!("over your {maximum_minutes}-minute maximum");
            match (urgent, over_maximum) {
                (true, true) => format!("Because {urgent_text} and {due} is waiting, {over}."),
                (true, false) => format!("Because {urgent_text}."),
                (false, _) => format!("Because {due} of due work is waiting, {over}."),
            }
        }
        IndicatorReason::GoodTime {
            minimum,
            minimum_minutes,
            due,
            new_minutes,
            urgent_judged,
            urgent_minutes,
            urgent_minutes_min,
            due_minutes,
            maximum_minutes,
        } => {
            let verb = match minimum {
                IndicatorMinimum::Setting => "waiting",
                IndicatorMinimum::Zero => "left",
            };
            let at = |minutes| minutes_beside_text(minutes, minimum_minutes);
            let due_door = due.map(|sum| {
                if sum.early_minutes == 0.0 {
                    format!("{} of due work is {verb}", at(sum.due_minutes))
                } else if sum.due_minutes == 0.0 {
                    format!(
                        "{} of early reviews {} are {verb}",
                        at(sum.early_minutes),
                        worth_text(sum.cutoff)
                    )
                } else {
                    format!(
                        "{} of due work and {} of early reviews {} are {verb}, {} together",
                        at(sum.due_minutes),
                        at(sum.early_minutes),
                        worth_text(sum.cutoff),
                        at(sum.total_minutes)
                    )
                }
            });
            let new_door = new_minutes
                .map(|minutes| format!("new cards worth {} fit today's target", at(minutes)));
            let enough = |each: &str| match minimum {
                IndicatorMinimum::Setting => {
                    format!(", {each}enough for your {minimum_minutes}-minute minimum")
                }
                IndicatorMinimum::Zero => String::new(),
            };
            let because = match (due_door, new_door) {
                (Some(due), Some(new)) => format!("Because {due}, and {new}{}", enough("each ")),
                (Some(door), None) | (None, Some(door)) => format!("Because {door}{}", enough("")),
                (None, None) => unreachable!("a good time is reached through due work or new cards"),
            };
            let not_higher = if due_minutes == 0.0 {
                "Not higher: there is no due work.".to_string()
            } else {
                let urgent = if !urgent_judged {
                    "urgency cannot be judged yet".to_string()
                } else if urgent_minutes == 0.0 {
                    "no due work counts as urgent".to_string()
                } else {
                    format!(
                        "only {} of due work is urgent",
                        minutes_beside_text(urgent_minutes, urgent_minutes_min)
                    )
                };
                format!(
                    "Not higher: {urgent}, and the {} {verb} is not over your {maximum_minutes}-minute maximum.",
                    minutes_beside_text(due_minutes, maximum_minutes)
                )
            };
            format!("{because}. {not_higher}")
        }
        IndicatorReason::TakeItOrLeaveIt {
            minimum,
            minimum_minutes,
            reached,
            short,
            new,
            guessable,
        }
        | IndicatorReason::TimeToBurn {
            minimum,
            minimum_minutes,
            reached,
            short,
            new,
            guessable,
        } => below(
            minimum,
            minimum_minutes,
            &short,
            Some(indicator_reason_early_text(Some(&reached), &short, minimum_minutes)),
            guessable,
            &new,
        ),
        IndicatorReason::Stop {
            minimum,
            minimum_minutes,
            short,
            new,
            guessable,
        } => below(
            minimum,
            minimum_minutes,
            &short,
            Some(indicator_reason_early_text(None, &short, minimum_minutes)),
            guessable,
            &new,
        ),
        IndicatorReason::BelowGood {
            minimum,
            minimum_minutes,
            short,
            new,
        } => below(
            minimum,
            minimum_minutes,
            &short,
            Some("Which of the three lower levels this is cannot be told until the efficiency estimate is ready.".to_string()),
            None,
            &new,
        ),
    }
}

/// A level with its number, as the owner named them; the three lowest not told apart have none.
fn level_numbered_text(level: IndicatorLevel) -> String {
    match level.number() {
        Some(number) => format!("{number} \"{}\"", level_text(level)),
        None => level_text(level).to_string(),
    }
}

/// A level's name, as the owner named them.
fn level_text(level: IndicatorLevel) -> &'static str {
    match level {
        IndicatorLevel::WorkNow => "You should absolutely work right now",
        IndicatorLevel::GoodTime => "This is a good time to work",
        IndicatorLevel::TakeItOrLeaveIt => "Take it or leave it",
        IndicatorLevel::TimeToBurn => "If you have time to burn",
        IndicatorLevel::Stop => "Seriously, stop",
        IndicatorLevel::BelowGood => "Nothing worth sitting down for yet",
    }
}

/// What a reference was taken over: `count` of the collection's `collection` (as "cards with a memory"), or the efficiency table's grid states.
fn reference_over_text(kind: IndicatorReferenceKind, count: usize, collection: &str) -> String {
    match kind {
        IndicatorReferenceKind::Collection => {
            format!("{} ({collection})", cards_text(count))
        }
        IndicatorReferenceKind::ModelGrid { collection_cards } => format!(
            "the efficiency table's {count} grid states, the model's estimate, as the collection has {} ({collection}), fewer than {INDICATOR_REFERENCE_COLLECTION_MIN}",
            cards_text(collection_cards)
        ),
    }
}

/// What differs between the key a table was built for and the one in use, in phrases.
fn efficiency_key_changes_text(changes: &[EfficiencyKeyPart]) -> String {
    let mut phrases: Vec<String> = Vec::new();
    for part in changes {
        let phrase = match part {
            EfficiencyKeyPart::ModelFit => "another model".to_string(),
            EfficiencyKeyPart::RecallThreshold => "another recall threshold".to_string(),
            EfficiencyKeyPart::ReshowGap => "another re-show gap".to_string(),
            EfficiencyKeyPart::FsrsRevision => {
                "another version of the memory model's library".to_string()
            }
            EfficiencyKeyPart::Seconds | EfficiencyKeyPart::Version | EfficiencyKeyPart::Recipe => {
                "another version of the efficiency table".to_string()
            }
            EfficiencyKeyPart::Unknown(name) => {
                format!("a version of the program that keys it also by {name}")
            }
        };
        if !phrases.contains(&phrase) {
            phrases.push(phrase);
        }
    }
    phrases.join(" and ")
}

/// Why there is no efficiency table, in a phrase.
fn efficiency_not_ready_text(not_ready: &EfficiencyNotReady) -> String {
    match not_ready {
        EfficiencyNotReady::Absent => "the index holds none (none has been built, or the index has been rebuilt since, which leaves it out); it needs building: run `shuhari-cli efficiency-build` with the same --data-dir".to_string(),
        EfficiencyNotReady::Stale { changes } => format!(
            "the table there was built for {} (run efficiency-build)",
            efficiency_key_changes_text(changes)
        ),
        EfficiencyNotReady::Unreadable { detail } => {
            format!("the table there cannot be read ({detail}; run efficiency-build)")
        }
        EfficiencyNotReady::Unsupported { reason } => {
            format!("no efficiency estimate at this threshold: {reason}")
        }
    }
}

/// What `status` says of the efficiency table.
fn efficiency_status_text(out: &mut String, efficiency: &SessionEfficiency) {
    out_line!(
        out,
        "efficiency table: {}",
        match &efficiency.status {
            EfficiencyStatus::Ready { states } => format!("ready ({states} grid states)"),
            EfficiencyStatus::NotReady(not_ready) => efficiency_not_ready_text(not_ready),
        }
    );
}

/// The efficiency of work not due: minutes at each of the settings' cut-offs of the cards not of the guessable kind, and those of the guessable kind left out; or why it is not estimated.
fn efficiency_text(out: &mut String, indicator: &Indicator) {
    match &indicator.efficiency {
        IndicatorEfficiency::NotReady(EfficiencyNotReady::Unsupported { reason }) => out_line!(
            out,
            "  efficiency of work not due: no efficiency estimate at this threshold ({reason}), so the levels below a good time are not told apart"
        ),
        IndicatorEfficiency::NotReady(not_ready) => out_line!(
            out,
            "  efficiency of work not due: estimating ({}), so the levels below a good time are not told apart",
            match not_ready {
                EfficiencyNotReady::Absent =>
                    "no table in the index; it needs building, with efficiency-build".to_string(),
                EfficiencyNotReady::Stale { .. } =>
                    "the table is for another model or settings".to_string(),
                EfficiencyNotReady::Unreadable { detail } =>
                    format!("the table cannot be read: {detail}"),
                EfficiencyNotReady::Unsupported { reason } => reason.to_string(),
            }
        ),
        IndicatorEfficiency::Unreferenced {
            grid_states,
            kind,
            reason,
        } => out_line!(
            out,
            "  efficiency of work not due: unknown; the table ({grid_states} grid states) is ready, but there is no reference minute over {}: {reason}",
            reference_over_text(
                *kind,
                match reason {
                    EfficiencyReferenceNone::Empty => 0,
                    EfficiencyReferenceNone::MinutesTooFew { states, .. }
                    | EfficiencyReferenceNone::NotPositive { states, .. } => *states,
                },
                "cards with a memory"
            )
        ),
        IndicatorEfficiency::Ready(efficient) => {
            let guessable = efficient.cards.iter().filter(|card| card.guessable).count();
            let unestimated = efficient
                .cards
                .iter()
                .filter(|card| card.efficiency.is_none())
                .count();
            out_line!(
                out,
                "  efficiency of work not due, the model's estimate: {} not due could be reviewed early; a review at the threshold buys {:.2} card-days a minute (over {}; table of {} grid states){}",
                cards_text(efficient.cards.len()),
                efficient.reference.card_days_per_minute,
                reference_over_text(
                    efficient.reference_kind,
                    efficient.reference.states,
                    "cards with a memory"
                ),
                efficient.grid_states,
                if unestimated > 0 {
                    format!("; {} with no estimate", cards_text(unestimated))
                } else {
                    String::new()
                }
            );
            let Some(early) = indicator.amounts.early else {
                out_line!(
                    out,
                    "    internal error: the efficiency is estimated with no early work worked out"
                );
                return;
            };
            for band in [early.good, early.fair, early.low] {
                out_line!(
                    out,
                    "    not due at {} or better: {} minutes ({}), the model's estimate",
                    percent_text(band.cutoff),
                    figure_beside(band.minutes, 1, &[indicator.minimum_minutes()]),
                    cards_text(band.cards)
                );
            }
            let share = GUESSABLE_ANSWER_SHARE_MIN;
            out_line!(
                out,
                "    left out, as they could be answered by guessing (their answer is on {} in {} or more of their deck's cards with an answer, in a deck of {} or more such cards; passed on first sight, never failed on a later day): {} minutes ({}) at {} or better, the model's estimate",
                share.cards,
                share.of,
                GUESSABLE_DECK_CARDS_MIN,
                figure_beside(early.guessable.minutes, 1, &[]),
                cards_text(early.guessable.cards),
                percent_text(early.guessable.cutoff)
            );
            out_line!(
                out,
                "    of the cards not due, those whose answer is common in their deck, passed on first sight and never failed on a later day, often guessed rather than known: {}",
                cards_text(guessable)
            );
        }
    }
}

/// Cards left unfinished, of each kind there is, and what they still cost.
fn unfinished_text(unfinished: &IndicatorUnfinished) -> String {
    let mut kinds = Vec::new();
    if unfinished.returns_cards > 0 {
        kinds.push(format!(
            "{} failed earlier and due back",
            unfinished.returns_cards
        ));
    }
    if unfinished.first_day_cards > 0 {
        kinds.push(format!(
            "{} in {} first day",
            unfinished.first_day_cards,
            if unfinished.first_day_cards == 1 {
                "its"
            } else {
                "their"
            }
        ));
    }
    let kinds = if kinds.is_empty() {
        String::new()
    } else {
        format!(" ({})", kinds.join(", "))
    };
    format!(
        "{}{kinds}, about {:.1} minutes",
        cards_text(unfinished.cards()),
        unfinished.minutes()
    )
}

/// What the usefulness indicator says, and the numbers behind it. A reading while reviewing says so, as its level can be higher than the reading to decide whether to start at the same moment.
fn indicator_text(out: &mut String, indicator: &Indicator) {
    let amounts = &indicator.amounts;
    let (name, minimum) = match indicator.minimum {
        IndicatorMinimum::Setting => (
            "indicator",
            format!("a minimum of {}", indicator.amount_min_minutes),
        ),
        IndicatorMinimum::Zero => (
            "indicator while reviewing",
            format!(
                "no minimum while reviewing (to start, {})",
                indicator.amount_min_minutes
            ),
        ),
    };
    out_line!(out, "{name}: {}", level_numbered_text(indicator.level));
    out_line!(out, "  why: {}", indicator_reason_text(&indicator.reason));
    if let Some(unfinished) = indicator.unfinished {
        out_line!(out, "  left unfinished: {}", unfinished_text(&unfinished));
    }
    out_line!(
        out,
        "  memory-saving work: {} minutes ({}) against {minimum} and a maximum of {}",
        figure_beside(
            amounts.memory_saving_minutes,
            1,
            &[indicator.minimum_minutes(), indicator.amount_max_minutes]
        ),
        cards_text(indicator.memory_saving_cards),
        indicator.amount_max_minutes
    );
    match indicator.reference {
        IndicatorReference::Known { u_ref, cards, kind } => out_line!(
            out,
            "  urgent: {} minutes ({}) saving at least {:.3} card-days a minute (the reference {u_ref:.3}, the median over {} when they come due)",
            figure_beside(amounts.urgent_minutes, 1, &[INDICATOR_URGENT_MINUTES_MIN]),
            cards_text(indicator.urgent_cards),
            indicator_urgent_cutoff(u_ref, indicator.urgent_reference_multiple),
            reference_over_text(kind, cards, "cards past their first day")
        ),
        IndicatorReference::Unknown { cards, kind, why } => out_line!(
            out,
            "  urgent: not judged; {}",
            match why {
                IndicatorReferenceUnknown::TooFew => format!(
                    "the reference rate is a median over at least {INDICATOR_REFERENCE_CARDS_MIN} that come due, and there are only {}",
                    reference_over_text(kind, cards, "cards past their first day")
                ),
                IndicatorReferenceUnknown::NotPositive { median } => format!(
                    "the reference rate, the median over {} when they come due, is {median:.3} card-days a minute, which is no cut-off (at this recall threshold a review when due mostly loses memory)",
                    reference_over_text(kind, cards, "cards past their first day")
                ),
            }
        ),
    }
    out_line!(
        out,
        "  new cards that fit: {}, {} minutes",
        indicator.new_fit_cards,
        figure_beside(amounts.new_fit_minutes, 1, &[indicator.minimum_minutes()])
    );
    if let Some(returning) = indicator.returning_soon {
        out_line!(
            out,
            "  returning: {} {} back, the first {}",
            cards_text(returning.cards),
            if returning.cards == 1 {
                "comes"
            } else {
                "come"
            },
            time_text(returning.first_at_ms)
        );
    }
    let share = indicator
        .cost_day_share()
        .map_or("nothing is held".to_string(), |share| {
            format!(
                "{:.2}% of about {:.0} cards' worth held",
                100.0 * share,
                indicator.holdings_cards
            )
        });
    out_line!(
        out,
        "  cost of waiting another day: {:.2} card-days, {share}; half of it is {}{}",
        indicator.cost_day_card_days,
        cards_text(indicator.cost_half.cards),
        if indicator.cost_half.card_ids.is_empty() {
            String::new()
        } else {
            format!(" ({})", indicator.cost_half.card_ids.join(", "))
        }
    );
    out_line!(
        out,
        "  on offer: {}",
        indicator_offer_text(
            indicator.on_offer_cards,
            indicator.not_due_cards,
            indicator.next_on_offer_ms
        )
    );
    for deck in &indicator.decks {
        out_line!(
            out,
            "  deck {}: {} left, {}; {}{}",
            deck.name,
            cards_text(deck.cards_left),
            match deck.days_left {
                Some(days) => format!(
                    "about {days:.0} days at the last {INDICATOR_DECK_RATE_DAYS} days' rate ({} introduced)",
                    deck.introduced_recent
                ),
                None => format!("none introduced in the last {INDICATOR_DECK_RATE_DAYS} days"),
            },
            first_day_text(&deck.first_day),
            deck.held
                .map_or(String::new(), |held| format!("; {}", deck_held_text(&held)))
        );
    }
    for deck in indicator
        .decks_all
        .iter()
        .filter(|deck| deck.cards_left == 0)
    {
        out_line!(
            out,
            "  deck {}: none left unseen; {}",
            deck.name,
            first_day_text(&deck.first_day)
        );
    }
    let answer = &indicator.answer;
    out_line!(
        out,
        "  answer seconds: {} recalled, {} not recalled{}",
        answer.recalled,
        answer.not_recalled,
        match answer.source {
            AnswerSecondsSource::Measured => format!(
                " (medians of {} and {} of your answers)",
                answer.observations_recalled, answer.observations_not_recalled
            ),
            AnswerSecondsSource::Default => format!(
                " (a default: only {} and {} of your answers, fewer than {ANSWER_TIME_OBSERVATIONS_MIN} or none of one kind)",
                answer.observations_recalled, answer.observations_not_recalled
            ),
        }
    );
    efficiency_text(out, indicator);
    if indicator.caveat_long_range {
        out_line!(
            out,
            "  note: the cost of a backlog rests on the model's predictions over long gaps, which your history cannot confirm"
        );
    }
}

/// Counts of `items` by the text `key` gives, in order of first appearance.
fn counts_text<T>(items: &[T], key: impl Fn(&T) -> String) -> String {
    let mut counts: Vec<(String, usize)> = Vec::new();
    for item in items {
        let key = key(item);
        match counts.iter_mut().find(|(seen, _)| *seen == key) {
            Some((_, count)) => *count += 1,
            None => counts.push((key, 1)),
        }
    }
    counts
        .iter()
        .map(|(key, count)| format!("{key} {count}"))
        .collect::<Vec<_>>()
        .join(", ")
}

fn efficiency_build_run(data: &DataDir) -> Result<(), Failure> {
    let mut session = session_open(data, StoreOpenMode::ReadOnly)?;
    efficiency_build_report(&mut session)
}

fn next_run(data: &DataDir) -> Result<(), Failure> {
    let mut session = session_open(data, StoreOpenMode::ReadOnly)?;
    let (outlook, indicator) = next_outlook(&mut session)?;
    stdout_write(&next_text(
        &outlook,
        "the scheduler's own choice",
        &indicator,
    ))
}

/// The scheduler's own choice now, as `next` shows it: with the indicator read as while reviewing, as the card put up will carry it.
fn next_outlook(session: &mut Session) -> Result<(SessionOutlook, Indicator), Error> {
    let outlook = session.peek(SchedulerAsk::Next, IndicatorMinimum::Zero)?;
    let indicator = outlook.indicator.clone().ok_or_else(|| {
        Error::Internal("the scheduler's own choice has no indicator".to_string())
    })?;
    Ok((outlook, indicator))
}

/// What `next` prints for a decision, with what was asked and the indicator at its moment.
fn next_text(outlook: &SessionOutlook, asked: &str, indicator: &Indicator) -> String {
    let decision = &outlook.decision;
    let survey = &decision.survey;
    let mut out = String::new();
    out_line!(out, "now: {}", time_text(outlook.now_ms));
    out_line!(out, "settings: {}", settings_text(&outlook.settings));
    out_line!(out, "model: event {}", outlook.model_fit_event_id);
    out_line!(out, "cards Shuhari schedules: {}", outlook.eligible);
    out_line!(out, "asked: {asked}");
    match &decision.choice {
        SchedulerChoice::Card(pick) => out_line!(
            out,
            "pick: {} ({}){}",
            pick.card_id,
            offer_text(&pick.offer),
            if pick.user_override {
                ", on request"
            } else {
                ""
            }
        ),
        SchedulerChoice::Nothing(nothing) => out_line!(
            out,
            "pick: nothing now; next at {}",
            nothing.any_at_ms().map_or("never".to_string(), time_text)
        ),
    }
    indicator_text(&mut out, indicator);
    out_line!(
        out,
        "lapse returns pending: {}",
        lapse_returns_text(&survey.lapse_returns())
    );
    out_line!(out, "learners: {}", learners_text(&survey.learners()));
    out_line!(out, "study: {}", intake_text(&survey.intake));
    out_line!(
        out,
        "new cards that fit: {}, their first days {:.2} minutes at their decks' figures, {}",
        survey.intake.new_fit,
        survey.intake.new_fit_minutes,
        room_text(survey.intake.room_ms)
    );
    out_line!(
        out,
        "on offer: {} ({})",
        survey.offered.len(),
        counts_text(&survey.offered, |offered| reason_text(&offered.offer))
    );
    for (place, offered) in survey
        .offered
        .iter()
        .take(NEXT_CANDIDATES_SHOWN)
        .enumerate()
    {
        out_line!(
            out,
            "  {place}. {} {}",
            offered.card_id,
            offer_text(&offered.offer)
        );
    }
    out_line!(
        out,
        "waiting: {} ({})",
        survey.waiting.len(),
        counts_text(&survey.waiting, |waiting| match waiting.wait {
            SchedulerWait::LapseReturn { .. } => "lapse return".to_string(),
            SchedulerWait::LearningConfirm { .. } => "learning, confirmation to come".to_string(),
            SchedulerWait::LearningHold { .. } => "held after its confirmation".to_string(),
            wait => wait_text(wait),
        })
    );
    for waiting in survey
        .waiting
        .iter()
        .filter(|waiting| {
            matches!(waiting.wait, SchedulerWait::LapseReturn { .. }) || waiting.wait.learner()
        })
        .take(NEXT_RETURNING_SHOWN)
    {
        out_line!(
            out,
            "  {} {}, on offer {}",
            waiting.card_id,
            wait_text(waiting.wait),
            waiting.until_ms.map_or("never".to_string(), time_text)
        );
    }
    out_line!(out, "anomalies: {}", survey.anomalies.len());
    for anomaly in &survey.anomalies {
        out_line!(
            out,
            "  {} {:?} at {} (now {})",
            anomaly.card_id,
            anomaly.kind,
            time_text(anomaly.time_ms),
            time_text(anomaly.now_ms)
        );
    }
    out
}

/// A card argument: `anki:<id>` or the bare Anki id.
fn card_arg(text: &str) -> Result<i64, Failure> {
    card_id_anki_parse(text)
        .or_else(|_| text.parse::<i64>())
        .map_err(|_| {
            Failure::User(format!(
                "--card {text:?} is neither anki:<id> nor an Anki card id"
            ))
        })
}

fn reviews_text(reviews: u64) -> String {
    match reviews {
        1 => "1 review".to_string(),
        n => format!("{n} reviews"),
    }
}

/// A card's browsing state as `browse` shows it, against the moment `now_ms`.
fn browse_state_text(status: &CardBrowseStatus, now_ms: i64) -> String {
    let state = match status.state {
        CardBrowseState::Unsupported => "unsupported".to_string(),
        CardBrowseState::Suspended => "suspended".to_string(),
        CardBrowseState::Anki => "in Anki (deck not handed over)".to_string(),
        CardBrowseState::New => "new".to_string(),
        CardBrowseState::Reset => "reset to new".to_string(),
        CardBrowseState::Learning => "learning".to_string(),
        CardBrowseState::Relearning => "relearning".to_string(),
        CardBrowseState::Scheduled {
            due_at_ms: Some(due_at_ms),
        } if due_at_ms <= now_ms => "due".to_string(),
        CardBrowseState::Scheduled {
            due_at_ms: Some(due_at_ms),
        } => format!("due {}", time_text(due_at_ms)),
        CardBrowseState::Scheduled { due_at_ms: None } => {
            "not due within the model's horizon".to_string()
        }
        CardBrowseState::Unscheduled => "unscheduled".to_string(),
    };
    format!("{state}, {}", reviews_text(status.reviews))
}

fn browse_run(data: &DataDir, query: &str, limit: u64) -> Result<(), Failure> {
    let mut session = session_open(data, StoreOpenMode::ReadOnly)?;
    let now_ms = session.store().now().time_ms;
    let found = session.browse_search(query, usize::try_from(limit).unwrap_or(usize::MAX))?;
    let mut out = String::new();
    for row in &found.rows {
        out_line!(
            out,
            "{}\t{}\t{}\t{}",
            card_id_anki(row.card_id),
            row.deck,
            browse_state_text(&row.status, now_ms),
            row.question
        );
    }
    let cards = |count: usize| match count {
        1 => "1 card".to_string(),
        n => format!("{n} cards"),
    };
    out_line!(
        out,
        "{}",
        match (found.total, found.rows.len()) {
            (0, _) if query.trim().is_empty() => "no cards".to_string(),
            (0, _) => "no cards match".to_string(),
            (total, shown) if shown < total => format!("showing {shown} of {}", cards(total)),
            (total, _) => cards(total),
        }
    );
    stdout_write(&out)
}

fn grade_text(grade: Grade) -> &'static str {
    match grade {
        Grade::Again => "Again",
        Grade::Hard => "Hard",
        Grade::Good => "Good",
        Grade::Easy => "Easy",
    }
}

fn browse_card_run(data: &DataDir, card: &str) -> Result<(), Failure> {
    let card_id = card_arg(card)?;
    let mut session = session_open(data, StoreOpenMode::ReadOnly)?;
    let now_ms = session.store().now().time_ms;
    let detail = session.browse_card(card_id)?;
    let mut out = String::new();
    out_line!(out, "card: {}", card_id_anki(detail.card_id));
    out_line!(out, "deck: {}", detail.deck);
    out_line!(
        out,
        "note type: {}",
        detail
            .notetype
            .as_deref()
            .unwrap_or("(not in the collection)")
    );
    out_line!(out, "tags: {}", detail.tags.join(" "));
    out_line!(out, "state: {}", browse_state_text(&detail.status, now_ms));
    for (ord, field) in detail.fields.iter().enumerate() {
        match &field.name {
            Some(name) => out_line!(out, "field {name}: {}", field.text),
            None => out_line!(out, "field {}: {}", ord + 1, field.text),
        }
    }
    match &detail.rendered {
        Ok(rendered) => {
            for (side, sounds) in [
                ("question", &rendered.question_sounds),
                ("answer", &rendered.answer_sounds),
            ] {
                if !sounds.is_empty() {
                    out_line!(out, "{side} sounds: {}", sounds.join(", "));
                }
            }
        }
        Err(reason) => out_line!(out, "cannot be shown: {reason}"),
    }
    if let Some(problem) = &detail.problem {
        out_line!(out, "history cannot be used: {problem}");
    }
    if let Some(prediction) = &detail.prediction {
        out_line!(
            out,
            "recall now: {:.4}; below the threshold {}",
            prediction.recall_now,
            prediction
                .due_at_ms
                .map_or("never within the model's horizon".to_string(), time_text)
        );
    }
    out_line!(out, "history: {}", detail.history.len());
    for review in &detail.history {
        let grade = review.grade.map_or("no grade", grade_text);
        let what = match review.source {
            CardBrowseSource::Anki { kind, role } => {
                let role = match role {
                    HistoryRowRole::Review => "review",
                    HistoryRowRole::Cram => "cram (not used)",
                    HistoryRowRole::Reset => "reset",
                    HistoryRowRole::Ungraded => "rescheduled (not used)",
                };
                format!("anki {role} (type {kind}): {grade}")
            }
            CardBrowseSource::Shuhari {
                stuck,
                guessed,
                corrected,
            } => {
                let mut marks = Vec::new();
                if stuck {
                    marks.push("stuck");
                }
                if guessed {
                    marks.push("guess");
                }
                if corrected {
                    marks.push("corrected");
                }
                if marks.is_empty() {
                    format!("shuhari: {grade}")
                } else {
                    format!("shuhari: {grade} ({})", marks.join(", "))
                }
            }
        };
        out_line!(out, "  {}  {what}", time_text(review.time_ms));
    }
    if detail.anki_rows_dropped > 0 {
        out_line!(
            out,
            "Anki rows after the handover that are not reviews, not used: {}",
            detail.anki_rows_dropped
        );
    }
    stdout_write(&out)
}

fn predict_run(data: &DataDir, card: &str) -> Result<(), Failure> {
    let card_id = card_arg(card)?;
    let mut session = session_open(data, StoreOpenMode::ReadOnly)?;
    let prediction = session.predict(card_id)?;
    let mut out = String::new();
    out_line!(out, "card: {}", prediction.card_id);
    out_line!(out, "eligibility: {:?}", prediction.eligibility);
    out_line!(out, "now: {}", time_text(prediction.now_ms));
    out_line!(out, "learning runs: {}", prediction.instances);
    out_line!(
        out,
        "lapses: {} (as Anki counts them for its rows; for Shuhari's, an answer not recalled at least {} after the run's previous review, once the run is past its first day's confirmation); first exposures: {}",
        prediction.lapses,
        duration_text(HISTORY_LAPSE_GAP_MIN_MS.unsigned_abs()),
        prediction.first_exposures
    );
    out_line!(
        out,
        "reviews marked as guesses (the model counts them as not recalled): {}",
        prediction.reviews_guessed
    );
    out_line!(
        out,
        "last shown in Shuhari: {}",
        prediction
            .last_shown_ms
            .map_or("never".to_string(), time_text)
    );
    match &prediction.memory {
        None => out_line!(out, "memory: none (no open learning run: a new card)"),
        Some(memory) => {
            out_line!(
                out,
                "memory: {} reviews in the open run, last {}",
                memory.reviews,
                time_text(memory.last_review_ms)
            );
            out_line!(
                out,
                "  stability {:.4} d (fast {:.4}), difficulty {:.4}",
                memory.stability,
                memory.stability_fast,
                memory.difficulty
            );
            out_line!(out, "  recall now: {:.4}", memory.recall_now);
            out_line!(
                out,
                "  below {} {}",
                prediction.recall_threshold,
                match (memory.crossing, memory.crossing_at_ms) {
                    (ModelCrossing::AlreadyBelow, _) => "from the last review on".to_string(),
                    (ModelCrossing::At { elapsed_ms }, Some(at_ms)) => format!(
                        "at {} ({elapsed_ms} ms after the last review)",
                        time_text(at_ms)
                    ),
                    (ModelCrossing::NotWithin { horizon_ms }, _) =>
                        format!("never within {horizon_ms} ms"),
                    (ModelCrossing::At { .. }, None) => "at a time out of range".to_string(),
                }
            );
        }
    }
    stdout_write(&out)
}

/// The grade `review-once` gives: required with show, refused with stuck, as a guess mark is.
fn review_once_grade(
    reveal: RevealArg,
    grade: Option<u8>,
    guessed: bool,
) -> Result<Option<Grade>, Failure> {
    if guessed && reveal == RevealArg::Stuck {
        return Err(Failure::User(
            "--reveal stuck cannot be a guess; leave out --guessed".to_string(),
        ));
    }
    match (reveal, grade) {
        (RevealArg::Show, Some(grade)) => grade_arg(grade).map(Some),
        (RevealArg::Show, None) => Err(Failure::User(
            "--reveal show needs a --grade (1 to 4)".to_string(),
        )),
        (RevealArg::Stuck, Some(_)) => Err(Failure::User(
            "--reveal stuck records a failure with no grade; leave out --grade".to_string(),
        )),
        (RevealArg::Stuck, None) => Ok(None),
    }
}

/// What `review-once` asks for.
fn review_once_ask(new: bool) -> SchedulerAsk {
    if new {
        SchedulerAsk::New
    } else {
        SchedulerAsk::Next
    }
}

fn grade_arg(grade: u8) -> Result<Grade, Failure> {
    Grade::from_rating(i64::from(grade))
        .ok_or_else(|| Failure::User(format!("--grade {grade} is not 1 to 4")))
}

fn review_once_run(
    data: &DataDir,
    reveal: RevealArg,
    grade: Option<u8>,
    ask: SchedulerAsk,
    guessed: bool,
) -> Result<(), Failure> {
    let grade = review_once_grade(reveal, grade, guessed)?;
    let mut session = session_open(data, StoreOpenMode::Existing)?;
    session.scripted_set(true);
    let before = session.store().events()?.len();
    let mut clock = ClockSystem;
    let next = match ask {
        SchedulerAsk::Next => session.review_next()?,
        SchedulerAsk::New => session.review_new()?,
    };
    let card = match next {
        SessionNext::Nothing(nothing) => {
            return stdout_write(&format!(
                "nothing to review now; next at {}; lapse returns pending: {}; learners: {}; study: {}\n",
                nothing
                    .nothing
                    .any_at_ms()
                    .map_or("never".to_string(), time_text),
                lapse_returns_text(&nothing.nothing.lapse_returns),
                learners_text(&nothing.nothing.learners),
                intake_text(&nothing.nothing.intake)
            ));
        }
        SessionNext::Presented(card) => card,
    };
    let efficiency = card.scheduler.efficiency.as_ref();
    eprintln!(
        "reviewing {} ({}{}) at {}",
        card.card_id,
        card.scheduler
            .pick_reason
            .as_ref()
            .map_or("no reason", |reason| reason.as_str()),
        efficiency
            .and_then(|efficiency| efficiency.card)
            .map_or(String::new(), |card| format!(
                ", efficiency {} (the model's estimate)",
                percent_text(card)
            )),
        level_numbered_text(card.indicator.level),
    );
    session.review_shown(clock.now().time_ms)?;
    match grade {
        None => {
            session.review_reveal(EventRevealButton::Stuck, clock.now().time_ms, Vec::new())?;
            let answer_shown_ms = clock.now().time_ms;
            refresh_report(&session.review_continue(
                answer_shown_ms,
                clock.now().time_ms,
                Vec::new(),
            )?);
        }
        Some(grade) => {
            session.review_reveal(EventRevealButton::Show, clock.now().time_ms, Vec::new())?;
            let answer_shown_ms = clock.now().time_ms;
            refresh_report(&session.review_grade(
                grade,
                guessed,
                answer_shown_ms,
                clock.now().time_ms,
                Vec::new(),
            )?);
        }
    }
    let events = session.store().events()?;
    events_print(&events[before..])
}

fn correct_run(
    data: &DataDir,
    review: &str,
    grade: Option<u8>,
    guessed: Option<bool>,
) -> Result<(), Failure> {
    if grade.is_none() && guessed.is_none() {
        return Err(Failure::User(
            "give a --grade, a --guessed true|false, or both".to_string(),
        ));
    }
    let grade = grade.map(grade_arg).transpose()?;
    let mut session = session_open(data, StoreOpenMode::Existing)?;
    let written = session.review_correct(review, grade, guessed)?;
    refresh_report(&written);
    events_print(&[written.event])
}

fn run(command: &Command) -> Result<(), Failure> {
    match command {
        Command::Import {
            data,
            collection,
            replace_everything,
        } => import_run(data, collection, *replace_everything),
        Command::DeckImport {
            data,
            package,
            remove_missing,
            preview,
        } => deck_import_run(data, package, *remove_missing, *preview),
        Command::Status { data } => status_run(data),
        Command::ExportEvents { data } => export_events_run(data),
        Command::Decks { data } => decks_run(data),
        Command::Handover { data, deck } => handover_run(data, *deck),
        Command::Settings { data, change } => {
            let change = change.change();
            settings_run(data, &change)?;
            if change.is_empty() {
                return Ok(());
            }
            efficiency_follow_run(data)
        }
        Command::ModelLoad { data, frozen } => {
            model_load_run(data, frozen)?;
            efficiency_follow_run(data)
        }
        Command::Fit { data, seeds } => {
            fit_run(data, *seeds)?;
            efficiency_follow_run(data)
        }
        Command::ModelDefault { data } => {
            model_default_run(data)?;
            efficiency_follow_run(data)
        }
        Command::EfficiencyBuild { data } => efficiency_build_run(data),
        Command::Next { data } => next_run(data),
        Command::Browse {
            data,
            query,
            limit,
            card,
        } => match card {
            Some(card) => browse_card_run(data, card),
            None => browse_run(data, query.as_deref().unwrap_or(""), *limit),
        },
        Command::Predict { data, card } => predict_run(data, card),
        Command::ReviewOnce {
            data,
            reveal,
            grade,
            new,
            guessed,
        } => review_once_run(data, *reveal, *grade, review_once_ask(*new), *guessed),
        Command::Correct {
            data,
            review,
            grade,
            guessed,
        } => correct_run(data, review, *grade, *guessed),
        Command::SyncSetup {
            data,
            server,
            user,
            password_file,
            setup_code_file,
        } => sync_setup_run(
            data,
            server,
            user,
            password_file,
            setup_code_file.as_deref(),
        ),
        Command::SyncPassword {
            data,
            new_password_file,
        } => sync_password_run(data, new_password_file),
        Command::Sync { data } => sync_run(data),
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let result = match env_retired_check(std::env::vars_os().map(|(name, _)| name)) {
        Ok(()) => run(&cli.command),
        Err(error) => Err(Failure::from(error)),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(Failure::User(message)) => {
            eprintln!("shuhari-cli: {message}");
            ExitCode::FAILURE
        }
        Err(Failure::Bug(error)) => panic!("internal error: {error:?}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shuhari_core::ErrorUser;
    use shuhari_core::settings::SETTINGS_NAMES;

    #[test]
    fn a_deck_s_first_day_reads_apart_with_no_cards_few_and_enough() {
        let cost = |runs: u64, runs_ended: u64| DeckCost {
            cost_ms: 150_000,
            runs,
            runs_ended,
            ended_ms: runs_ended as i64 * 180_000,
            going_ms: (runs - runs_ended) as i64 * 120_000,
        };
        let none = first_day_text(&DeckCost::PRIOR);
        let rough = first_day_text(&cost(6, 4));
        let settled = first_day_text(&cost(30, 30));
        let going = first_day_text(&cost(2, 0));
        for text in [&none, &rough, &settled, &going] {
            assert!(!text.is_empty());
        }
        let all = [&none, &rough, &settled, &going];
        for (index, text) in all.iter().enumerate() {
            assert!(all[index + 1..].iter().all(|other| other != text));
        }
        // The raw means are shown, for a reader checking the figure.
        assert!(rough.contains("3.00") && rough.contains("2.00"));
    }

    #[test]
    fn a_deck_held_by_its_first_day_s_cost_says_against_what() {
        let room = deck_held_text(&IndicatorDeckHeld::Room {
            first_day_minutes: 2.31,
            room_minutes: 1.4,
        });
        let target = deck_held_text(&IndicatorDeckHeld::Target {
            first_day_minutes: 3.5,
            target_minutes: 3.0,
        });
        assert!(!room.is_empty() && room != target);
        assert!(room.contains("2.3") && room.contains("1.4"));
        assert!(target.contains("New card"));
    }

    #[test]
    fn the_room_reads_as_left_or_as_over_the_target_never_negative() {
        let left = room_text(84_000);
        let over = room_text(-124_800);
        assert!(left.contains("1.40") && over.contains("2.08"));
        assert!(!over.contains('-') && left != over);
    }

    #[test]
    fn user_errors_are_reported_and_others_are_bugs() {
        assert!(matches!(
            Failure::from(Error::User(ErrorUser::StoreMissing {
                dir: PathBuf::from("/x")
            })),
            Failure::User(_)
        ));
        assert!(matches!(
            Failure::from(Error::Output(std::io::Error::from(
                std::io::ErrorKind::BrokenPipe
            ))),
            Failure::User(_)
        ));
        assert!(matches!(
            Failure::from(Error::Internal("x".to_string())),
            Failure::Bug(_)
        ));
    }

    /// A written event of `kind` with `payload`, and the parts of what is in force it did not become.
    fn written(kind: &str, payload: String, not_in_force: usize) -> SessionWritten {
        let part = |index: usize| shuhari_core::event_ledger::EventNotInForce {
            part: format!("test-part-{index}"),
            in_force: shuhari_core::event_ledger::EventLater {
                event_id: format!("test-in-force-{index}"),
                device_id: "test-device".to_string(),
                time_ms: 1_800_000_000_000,
            },
        };
        SessionWritten {
            event: EventRecord {
                seq: 1,
                event_id: "test-written".to_string(),
                device_id: "test-here".to_string(),
                format_version: 1,
                time_ms: 1_700_000_000_000,
                utc_offset_minutes: 0,
                kind: kind.to_string(),
                payload,
                origin_seq: None,
            },
            refresh_problem: None,
            not_in_force: (0..not_in_force).map(part).collect(),
        }
    }

    #[test]
    fn a_model_written_is_called_in_use_only_when_it_is() {
        // A model-fit event as a store wrote it.
        let events = std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../core/tests/fixtures/store-v1-session3/events.jsonl"),
        )
        .unwrap();
        let line: serde_json::Value = events
            .lines()
            .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
            .find(|line| line["kind"] == "model-fit")
            .unwrap();
        let payload = line["payload"].to_string();
        let text = |not_in_force| {
            let mut out = String::new();
            let written = written("model-fit", payload.clone(), not_in_force);
            assert!(model_written_text(&mut out, &written).is_ok());
            out
        };
        let (in_use, not_in_use) = (text(0), text(1));
        assert!(in_use.contains("in use") && in_use.contains("test-written"));
        assert!(!not_in_use.contains("model in use"), "{not_in_use}");
        assert!(not_in_use.contains("test-written") && not_in_use.contains("test-in-force-0"));
        assert!(not_in_use.contains("test-part-0"));
    }

    #[test]
    fn settings_written_name_each_part_not_in_force_and_what_is() {
        let settings = Settings::defaults();
        let text = |not_in_force| {
            let mut out = String::new();
            settings_written_text(
                &mut out,
                &written("settings", "{}".to_string(), not_in_force),
                &settings,
            );
            out
        };
        let (in_force, half, none) = (text(0), text(1), text(2));
        assert_eq!(in_force.lines().count(), 1);
        assert_ne!(in_force, half);
        for text in [&half, &none] {
            assert!(text.contains("test-written") && text.contains("test-in-force-0"));
        }
        assert!(none.contains("test-part-1") && !half.contains("test-part-1"));
    }

    #[test]
    fn relative_data_dir_is_refused() {
        let result = store_open(
            &DataDir {
                data_dir: PathBuf::from("relative/dir"),
            },
            StoreOpenMode::Existing,
        );
        assert!(matches!(result, Err(Failure::User(_))));
    }

    #[test]
    fn moment_text_shows_out_of_range_values_raw() {
        let normal = moment_text(1_800_000_000_000, -360);
        assert!(normal.ends_with("-06:00"), "{normal}");
        for (time_ms, offset) in [
            (1_800_000_000_000, 100_000),
            (1_800_000_000_000, i64::MAX),
            (i64::MAX, 0),
        ] {
            let text = moment_text(time_ms, offset);
            assert!(
                text.contains(&time_ms.to_string()) && text.contains(&offset.to_string()),
                "{text}"
            );
        }
    }

    fn parse(args: &[&str]) -> Result<Cli, clap::Error> {
        Cli::try_parse_from(
            ["shuhari-cli"]
                .iter()
                .chain(args)
                .chain(&["--data-dir", "/d"]),
        )
    }

    #[test]
    fn malformed_arguments_are_refused_before_anything_runs() {
        for args in [
            &["review-once", "--reveal", "show", "--grade", "5"][..],
            &["review-once", "--reveal", "show", "--grade", "0"],
            &["review-once", "--reveal", "peek"],
            &["correct", "--review", "r", "--grade", "7"],
            &["handover", "--deck", "x"],
            &["fit", "--seeds", "0"],
            &["fit", "--seeds", "-1"],
            &["fit", "--seeds", "1001"],
            &["fit", "--seed", "1"],
            &["settings", "--recall-threshold", "high"],
            &["settings", "--efficiency-good", "most"],
            &["settings", "--learning-confirm", "5m"],
            &["settings", "--learning-confirm"],
            &["correct", "--review", "r", "--guessed", "maybe"],
            &["correct", "--review", "r", "--guessed"],
            // Flags that ask to work ahead or set a floor are refused: every card that may be shown is on offer.
            &["review-once", "--reveal", "show", "--grade", "3", "--ahead"],
            &[
                "review-once",
                "--reveal",
                "show",
                "--grade",
                "3",
                "--floor",
                "2",
            ],
            &["next", "--ahead"],
            &["next", "--floor", "1"],
            &[
                "review-once",
                "--reveal",
                "show",
                "--grade",
                "3",
                "--guessed",
                "true",
            ],
        ] {
            assert!(parse(args).is_err(), "{args:?}");
        }
        for args in [
            &["review-once", "--reveal", "stuck", "--new"][..],
            &[
                "review-once",
                "--reveal",
                "show",
                "--grade",
                "3",
                "--guessed",
            ],
            &["correct", "--review", "r", "--guessed", "false"],
            &["correct", "--review", "r", "--grade", "2"],
            &["next"],
            &[
                "settings",
                "--daily-target-minutes",
                "25",
                "--amount-min-minutes",
                "2.5",
            ],
            &["settings", "--learning-confirm", "randomised"],
            &["settings", "--learning-confirm", "1m"],
        ] {
            assert!(parse(args).is_ok(), "{args:?}");
        }
    }

    #[test]
    fn review_once_asks_for_what_its_flags_say() {
        let ask = |args: &[&str]| match parse(args).unwrap().command {
            Command::ReviewOnce { new, .. } => review_once_ask(new),
            _ => panic!("not review-once"),
        };
        let base = ["review-once", "--reveal", "stuck"];
        assert_eq!(ask(&base), SchedulerAsk::Next);
        assert_eq!(ask(&[&base[..], &["--new"]].concat()), SchedulerAsk::New);
    }

    #[test]
    fn review_once_needs_a_grade_exactly_when_the_answer_is_shown() {
        assert!(matches!(
            review_once_grade(RevealArg::Show, None, false),
            Err(Failure::User(_))
        ));
        assert!(matches!(
            review_once_grade(RevealArg::Stuck, Some(3), false),
            Err(Failure::User(_))
        ));
        assert!(matches!(
            review_once_grade(RevealArg::Show, Some(3), false),
            Ok(Some(Grade::Good))
        ));
        assert!(matches!(
            review_once_grade(RevealArg::Stuck, None, false),
            Ok(None)
        ));
        // A guess marks a grade, never a stuck press.
        assert!(matches!(
            review_once_grade(RevealArg::Show, Some(1), true),
            Ok(Some(Grade::Again))
        ));
        assert!(matches!(
            review_once_grade(RevealArg::Stuck, None, true),
            Err(Failure::User(_))
        ));
    }

    #[test]
    fn a_correction_needs_a_grade_or_a_mark() {
        let data = DataDir {
            data_dir: PathBuf::from("/nowhere"),
        };
        assert!(matches!(
            correct_run(&data, "r", None, None),
            Err(Failure::User(_))
        ));
    }

    #[test]
    fn durations_are_shown_in_the_largest_readable_unit() {
        assert_eq!(duration_text(12 * 60_000), "12 minutes");
        assert_eq!(duration_text(90 * 60_000), "1.5 hours");
        assert_eq!(duration_text(36 * 3_600_000), "1.5 days");
        assert_eq!(
            crossing_text(ModelCrossing::At {
                elapsed_ms: 30 * 60_000
            }),
            "after 30 minutes"
        );
        assert_ne!(
            crossing_text(ModelCrossing::AlreadyBelow),
            crossing_text(ModelCrossing::NotWithin { horizon_ms: 1 })
        );
    }

    #[test]
    fn close_losses_never_read_as_one_number() {
        let a = loss_against_text(0.524_332_1, 0.524_332_4);
        assert!(a.contains("e-7"), "{a}");
        assert_ne!(a, loss_against_text(0.524_332_4, 0.524_332_1));
        assert_ne!(
            kind_text(ModelFitKind::RecallKeepsFalling),
            kind_text(ModelFitKind::RecallLevelsOff)
        );
    }

    #[test]
    fn a_fit_with_no_request_on_record_reads_as_asked_for() {
        let absent = fit_request_text(None);
        assert_eq!(absent, fit_request_text(Some(&EventModelFitRequest::Asked)));
        assert_ne!(
            absent,
            fit_request_text(Some(&EventModelFitRequest::Automatic))
        );
    }

    #[test]
    fn card_arguments_take_either_form() {
        assert!(matches!(card_arg("anki:17"), Ok(17)));
        assert!(matches!(card_arg("17"), Ok(17)));
        assert!(matches!(card_arg("card 17"), Err(Failure::User(_))));
    }

    fn fixture_copy(to: &Path) {
        let from =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures/store-v1/data");
        fn copy(from: &Path, to: &Path) {
            std::fs::create_dir_all(to).unwrap();
            for entry in std::fs::read_dir(from).unwrap() {
                let entry = entry.unwrap();
                let target = to.join(entry.file_name());
                if entry.file_type().unwrap().is_dir() {
                    copy(&entry.path(), &target);
                } else {
                    std::fs::copy(entry.path(), target).unwrap();
                }
            }
        }
        copy(&from, to);
    }

    /// Every setting, from its flag to the settings in force: a value one flag or mapping drops fails here.
    #[test]
    fn every_setting_goes_from_its_flag_to_the_settings_in_force() {
        // Each valid on its own, and none the default.
        let samples = [
            ("recall_threshold", "0.8"),
            ("reshow_gap_ms", "30000"),
            ("learning_confirm", "10m"),
            ("amount_min_minutes", "3.5"),
            ("amount_max_minutes", "45"),
            ("urgent_reference_multiple", "2.5"),
            ("daily_target_minutes", "25"),
            ("efficiency_good", "0.95"),
            ("efficiency_fair", "0.75"),
            ("efficiency_low", "0.45"),
            ("refit_after_reviews", "250"),
        ];
        let names: Vec<&str> = samples.iter().map(|(name, _)| *name).collect();
        assert_eq!(names, SETTINGS_NAMES);
        let root = tempfile::tempdir().unwrap();
        let data = DataDir {
            data_dir: root.path().join("data"),
        };
        fixture_copy(&data.data_dir);
        for (name, value) in samples {
            let flag = format!("--{}", name.replace('_', "-"));
            let cli = parse(&["settings", &flag, value])
                .unwrap_or_else(|error| panic!("{flag}: {error}"));
            let Command::Settings { change, .. } = &cli.command else {
                panic!("not the settings command")
            };
            let mut session =
                session_open(&data, StoreOpenMode::Existing).unwrap_or_else(|_| panic!("open"));
            session
                .settings_set(&change.change())
                .unwrap_or_else(|error| panic!("{name}: {error}"));
            let settings = session.settings().unwrap_or_else(|_| panic!("settings"));
            let shown = settings
                .values()
                .into_iter()
                .find(|(shown, _)| *shown == name)
                .map(|(_, value)| value);
            assert_eq!(shown.as_deref(), Some(value), "{name}");
        }
    }

    #[test]
    fn next_writes_nothing() {
        let root = tempfile::tempdir().unwrap();
        let data = DataDir {
            data_dir: root.path().join("data"),
        };
        fixture_copy(&data.data_dir);
        // The fixture's Turkish deck, and the committed frozen file.
        handover_run(&data, 1_700_000_000_001).unwrap_or_else(|_| panic!("handover"));
        let frozen =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../research/frozen/owner-2026-11-10.json");
        model_load_run(&data, &frozen).unwrap_or_else(|_| panic!("model load"));
        let log = data.data_dir.join("shuhari.db");
        let before = std::fs::read(&log).unwrap();
        next_run(&data).unwrap_or_else(|_| panic!("next"));
        assert_eq!(std::fs::read(&log).unwrap(), before);
    }

    /// Every word of the confirmation setting is a value of its flag, and nothing else is: the flag's values are the core's words.
    #[test]
    fn the_confirmation_flag_takes_the_core_s_words() {
        use shuhari_core::event::EventLearningConfirm;
        for word in EventLearningConfirm::WORDS {
            let Command::Settings { change, .. } = parse(&["settings", "--learning-confirm", word])
                .unwrap()
                .command
            else {
                panic!("not settings")
            };
            assert_eq!(
                change
                    .change()
                    .learning_confirm
                    .map(|value| value.to_string()),
                Some(word.to_string())
            );
        }
    }

    #[test]
    fn next_and_review_once_go_through_a_first_day() {
        let root = tempfile::tempdir().unwrap();
        let data = DataDir {
            data_dir: root.path().join("data"),
        };
        fixture_copy(&data.data_dir);
        handover_run(&data, 1_700_000_000_001).unwrap_or_else(|_| panic!("handover"));
        model_default_run(&data).unwrap_or_else(|_| panic!("model-default"));
        // A new card failed: a learner, waiting for its re-show; `next` says so.
        review_once_run(&data, RevealArg::Show, Some(1), SchedulerAsk::New, false)
            .unwrap_or_else(|_| panic!("review-once"));
        let (outlook, indicator) = next_outlook(
            &mut session_open(&data, StoreOpenMode::ReadOnly).unwrap_or_else(|_| panic!("open")),
        )
        .unwrap_or_else(|_| panic!("next"));
        let text = next_text(&outlook, "", &indicator);
        assert_eq!(outlook.decision.survey.learners().waiting, 1);
        for needle in ["learners:", "study:", "new cards that fit:"] {
            assert!(text.contains(needle), "{needle} in {text}");
        }
        let store = store_open(&data, StoreOpenMode::ReadOnly).unwrap_or_else(|_| panic!("open"));
        let events = store.events().unwrap();
        let last: serde_json::Value =
            serde_json::from_str(&events.last().unwrap().payload).unwrap();
        assert_eq!(last["scheduler"]["pick_reason"], "new");
        assert_eq!(
            last["scheduler"]["assignment"]["experiment"],
            "learning-confirm-delay"
        );
    }

    #[test]
    fn review_once_writes_a_scripted_review_naming_the_cli() {
        let root = tempfile::tempdir().unwrap();
        let data = DataDir {
            data_dir: root.path().join("data"),
        };
        fixture_copy(&data.data_dir);
        handover_run(&data, 1_700_000_000_001).unwrap_or_else(|_| panic!("handover"));
        model_default_run(&data).unwrap_or_else(|_| panic!("model-default"));
        review_once_run(&data, RevealArg::Stuck, None, SchedulerAsk::New, false)
            .unwrap_or_else(|_| panic!("review-once"));
        let store = store_open(&data, StoreOpenMode::ReadOnly).unwrap_or_else(|_| panic!("open"));
        let events = store.events().unwrap();
        let last: serde_json::Value =
            serde_json::from_str(&events.last().unwrap().payload).unwrap();
        assert_eq!(events.last().unwrap().kind, "review");
        assert_eq!(last["scripted"], true);
        assert_eq!(last["client"]["name"], "shuhari-cli");
        assert_eq!(last["reveal_button"], "stuck");
        assert!(last["continued_ms"].is_i64());
    }

    #[test]
    fn every_level_reads_differently() {
        let levels = [
            IndicatorLevel::WorkNow,
            IndicatorLevel::GoodTime,
            IndicatorLevel::TakeItOrLeaveIt,
            IndicatorLevel::TimeToBurn,
            IndicatorLevel::Stop,
            IndicatorLevel::BelowGood,
        ];
        let mut texts: Vec<&str> = levels.iter().map(|level| level_text(*level)).collect();
        assert!(texts.iter().all(|text| !text.is_empty()));
        texts.sort();
        texts.dedup();
        assert_eq!(texts.len(), levels.len());
    }

    #[test]
    fn status_and_next_print_the_indicator_and_say_when_there_is_none() {
        let root = tempfile::tempdir().unwrap();
        let data = DataDir {
            data_dir: root.path().join("data"),
        };
        fixture_copy(&data.data_dir);
        // No model yet: status says there is no indicator, and why.
        let mut session =
            session_open(&data, StoreOpenMode::ReadOnly).unwrap_or_else(|_| panic!("open"));
        let mut none = String::new();
        status_indicator_text(&mut none, &mut session).unwrap_or_else(|_| panic!("status"));
        assert!(none.starts_with("indicator: unavailable: "), "{none}");
        drop(session);
        handover_run(&data, 1_700_000_000_001).unwrap_or_else(|_| panic!("handover"));
        model_default_run(&data).unwrap_or_else(|_| panic!("model-default"));
        let mut session =
            session_open(&data, StoreOpenMode::ReadOnly).unwrap_or_else(|_| panic!("open"));
        let mut status = String::new();
        status_indicator_text(&mut status, &mut session).unwrap_or_else(|_| panic!("status"));
        let (outlook, indicator) = next_outlook(&mut session).unwrap_or_else(|_| panic!("next"));
        let next = next_text(&outlook, "", &indicator);
        for text in [&status, &next] {
            for needle in [
                "memory-saving work:",
                "urgent:",
                "cost of waiting another day:",
                "answer seconds:",
                "efficiency of work not due:",
            ] {
                assert!(text.contains(needle), "{needle} in {text}");
            }
        }
    }

    #[test]
    fn status_reads_the_indicator_to_start_and_next_and_review_once_as_while_reviewing() {
        let root = tempfile::tempdir().unwrap();
        let data = DataDir {
            data_dir: root.path().join("data"),
        };
        fixture_copy(&data.data_dir);
        handover_run(&data, 1_700_000_000_001).unwrap_or_else(|_| panic!("handover"));
        model_default_run(&data).unwrap_or_else(|_| panic!("model-default"));
        let mut session =
            session_open(&data, StoreOpenMode::ReadOnly).unwrap_or_else(|_| panic!("open"));
        // The learned card due and two new cards: far under the minimum to start, work enough while reviewing.
        let mut status = String::new();
        status_indicator_text(&mut status, &mut session).unwrap_or_else(|_| panic!("status"));
        let (outlook, indicator) = next_outlook(&mut session).unwrap_or_else(|_| panic!("next"));
        let next = next_text(&outlook, "", &indicator);
        let starting = session
            .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
            .unwrap_or_else(|_| panic!("peek"))
            .indicator
            .unwrap();
        assert_eq!(
            (starting.level, indicator.level, indicator.minimum),
            (
                IndicatorLevel::BelowGood,
                IndicatorLevel::GoodTime,
                IndicatorMinimum::Zero
            )
        );
        let line = |text: &str, prefix: &str| {
            text.lines()
                .find(|line| line.starts_with(prefix))
                .unwrap_or_else(|| panic!("{prefix} in {text}"))
                .to_string()
        };
        // Each names its own reading, and the two lines read differently.
        assert!(status.starts_with("indicator: "), "{status}");
        assert!(next.contains("\nindicator while reviewing: "), "{next}");
        assert_ne!(
            line(&status, "  memory-saving work:"),
            line(&next, "  memory-saving work:")
        );
        assert!(status.contains(&level_numbered_text(IndicatorLevel::BelowGood)));
        assert!(next.contains(&level_numbered_text(IndicatorLevel::GoodTime)));
        drop(session);
        // The review `review-once` writes records the reading while reviewing.
        review_once_run(&data, RevealArg::Show, Some(3), SchedulerAsk::Next, false)
            .unwrap_or_else(|_| panic!("review-once"));
        let store = store_open(&data, StoreOpenMode::ReadOnly).unwrap_or_else(|_| panic!("open"));
        let last: serde_json::Value =
            serde_json::from_str(&store.events().unwrap().last().unwrap().payload).unwrap();
        assert_eq!(
            (
                &last["scheduler"]["indicator"]["level"],
                &last["scheduler"]["indicator"]["amount_min"]
            ),
            (&serde_json::json!("good-time"), &serde_json::json!("zero"))
        );
    }

    #[test]
    fn work_near_none_while_reviewing_never_reads_as_none() {
        let root = tempfile::tempdir().unwrap();
        let data = DataDir {
            data_dir: root.path().join("data"),
        };
        fixture_copy(&data.data_dir);
        handover_run(&data, 1_700_000_000_001).unwrap_or_else(|_| panic!("handover"));
        model_default_run(&data).unwrap_or_else(|_| panic!("model-default"));
        let mut session =
            session_open(&data, StoreOpenMode::ReadOnly).unwrap_or_else(|_| panic!("open"));
        let (_, mut indicator) = next_outlook(&mut session).unwrap_or_else(|_| panic!("next"));
        // A few seconds of work: against no minimum it is a level's worth, and shown as more than none.
        indicator.amounts.memory_saving_minutes = 0.04;
        indicator.amounts.new_fit_minutes = 0.04;
        let mut out = String::new();
        indicator_text(&mut out, &indicator);
        for prefix in ["  memory-saving work: ", "  new cards that fit: "] {
            let line = out
                .lines()
                .find(|line| line.starts_with(prefix))
                .unwrap_or_else(|| panic!("{prefix} in {out}"));
            assert!(line.contains("0.04 minutes"), "{line}");
        }
    }

    #[test]
    fn the_indicator_heads_with_its_level_and_cards_left_unfinished_go_on_the_line_under_it() {
        let root = tempfile::tempdir().unwrap();
        let data = DataDir {
            data_dir: root.path().join("data"),
        };
        fixture_copy(&data.data_dir);
        handover_run(&data, 1_700_000_000_001).unwrap_or_else(|_| panic!("handover"));
        model_default_run(&data).unwrap_or_else(|_| panic!("model-default"));
        let mut session =
            session_open(&data, StoreOpenMode::ReadOnly).unwrap_or_else(|_| panic!("open"));
        let indicator = session
            .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
            .unwrap_or_else(|_| panic!("peek"))
            .indicator
            .unwrap();
        assert_eq!(indicator.unfinished, None);
        let text = |indicator: &Indicator| {
            let mut out = String::new();
            indicator_text(&mut out, indicator);
            out.lines().map(str::to_string).collect::<Vec<String>>()
        };
        let none = text(&indicator);
        let headline = format!("indicator: {}", level_numbered_text(indicator.level));
        assert_eq!(none[0], headline);
        // Why the level is what it is, directly under it.
        assert_eq!(
            none[1],
            format!("  why: {}", indicator_reason_text(&indicator.reason))
        );
        // Of each kind, and of both: the headline is the level all the same, the reason under it, and the cards left unfinished are the line under that, reading differently for each.
        let unfinished = |returns_cards: usize, first_day_cards: usize| {
            text(&Indicator {
                unfinished: Some(IndicatorUnfinished {
                    returns_cards,
                    returns_minutes: 0.2 * returns_cards as f64,
                    first_day_cards,
                    first_day_minutes: 0.5 * first_day_cards as f64,
                }),
                ..indicator.clone()
            })
        };
        let mut seconds = Vec::new();
        for lines in [unfinished(3, 0), unfinished(0, 2), unfinished(3, 2)] {
            assert_eq!(lines[..2], none[..2]);
            assert_eq!(lines.len(), none.len() + 1, "{lines:?}");
            assert_eq!(lines[3..], none[2..]);
            assert!(lines[2].starts_with("  "), "{lines:?}");
            assert!(!none.contains(&lines[2]), "{lines:?}");
            seconds.push(lines[2].clone());
        }
        seconds.sort();
        seconds.dedup();
        assert_eq!(seconds.len(), 3);
    }

    use shuhari_core::indicator::IndicatorReasonRaise;

    /// The reasons both the command-line tool and Home word, with the text each must give (`app/src/test-support/indicator-reason-cases.json`).
    const INDICATOR_REASON_CASES: &str =
        include_str!("../../app/src/test-support/indicator-reason-cases.json");

    /// A reason as the app sends it (`shuhari_app::dto::IndicatorReason`), read back into the core's.
    fn indicator_reason_from_json(json: &serde_json::Value) -> IndicatorReason {
        let number = |json: &serde_json::Value, key: &str| {
            json[key]
                .as_f64()
                .unwrap_or_else(|| panic!("{key} in {json}"))
        };
        let flag = |key: &str| {
            json[key]
                .as_bool()
                .unwrap_or_else(|| panic!("{key} in {json}"))
        };
        let minimum = || match json["minimum"].as_str() {
            Some("setting") => IndicatorMinimum::Setting,
            Some("zero") => IndicatorMinimum::Zero,
            other => panic!("minimum {other:?}"),
        };
        let sum = |json: &serde_json::Value| IndicatorReasonSum {
            due_minutes: number(json, "due_minutes"),
            cutoff: number(json, "cutoff"),
            early_minutes: number(json, "early_minutes"),
            total_minutes: number(json, "total_minutes"),
        };
        let level = |json: &serde_json::Value| match json.as_str() {
            Some("good-time") => IndicatorLevel::GoodTime,
            Some("take-it-or-leave-it") => IndicatorLevel::TakeItOrLeaveIt,
            Some("time-to-burn") => IndicatorLevel::TimeToBurn,
            other => panic!("level {other:?}"),
        };
        let new = || {
            let new = &json["new"];
            match new["kind"].as_str() {
                Some("none-unseen") => IndicatorReasonNew::NoneUnseen,
                Some("target-zero") => IndicatorReasonNew::TargetZero,
                Some("too-dear") => IndicatorReasonNew::TooDear {
                    first_day_minutes: number(new, "first_day_minutes"),
                    target_minutes: number(new, "target_minutes"),
                },
                Some("target-used") => IndicatorReasonNew::TargetUsed {
                    admits_at_ms: new["admits_at_ms"].as_i64(),
                },
                Some("short") => IndicatorReasonNew::Short {
                    minutes: number(new, "minutes"),
                },
                other => panic!("new {other:?}"),
            }
        };
        let guessable = || {
            let guessable = json.get("guessable")?;
            Some(IndicatorReasonGuessable {
                minutes: number(guessable, "minutes"),
                raise: guessable.get("raise").map(|raise| IndicatorReasonRaise {
                    level: level(&raise["level"]),
                    cutoff: number(raise, "cutoff"),
                    minutes: number(raise, "minutes"),
                }),
            })
        };
        let minimum_minutes = || number(json, "minimum_minutes");
        match json["kind"].as_str() {
            Some("work-now") => IndicatorReason::WorkNow {
                urgent: flag("urgent"),
                urgent_minutes: number(json, "urgent_minutes"),
                urgent_minutes_min: number(json, "urgent_minutes_min"),
                over_maximum: flag("over_maximum"),
                due_minutes: number(json, "due_minutes"),
                maximum_minutes: number(json, "maximum_minutes"),
            },
            Some("good-time") => IndicatorReason::GoodTime {
                minimum: minimum(),
                minimum_minutes: minimum_minutes(),
                due: json.get("due").map(sum),
                new_minutes: json.get("new_minutes").map(|_| number(json, "new_minutes")),
                urgent_judged: flag("urgent_judged"),
                urgent_minutes: number(json, "urgent_minutes"),
                urgent_minutes_min: number(json, "urgent_minutes_min"),
                due_minutes: number(json, "due_minutes"),
                maximum_minutes: number(json, "maximum_minutes"),
            },
            Some("take-it-or-leave-it") => IndicatorReason::TakeItOrLeaveIt {
                minimum: minimum(),
                minimum_minutes: minimum_minutes(),
                reached: sum(&json["reached"]),
                short: sum(&json["short"]),
                new: new(),
                guessable: guessable(),
            },
            Some("time-to-burn") => IndicatorReason::TimeToBurn {
                minimum: minimum(),
                minimum_minutes: minimum_minutes(),
                reached: sum(&json["reached"]),
                short: sum(&json["short"]),
                new: new(),
                guessable: guessable(),
            },
            Some("stop") => IndicatorReason::Stop {
                minimum: minimum(),
                minimum_minutes: minimum_minutes(),
                short: sum(&json["short"]),
                new: new(),
                guessable: guessable(),
            },
            Some("below-good") => IndicatorReason::BelowGood {
                minimum: minimum(),
                minimum_minutes: minimum_minutes(),
                short: sum(&json["short"]),
                new: new(),
            },
            other => panic!("kind {other:?}"),
        }
    }

    #[test]
    fn each_reason_reads_as_the_cases_shared_with_home_say() {
        let cases: serde_json::Value = serde_json::from_str(INDICATOR_REASON_CASES).unwrap();
        let cases = cases["cases"].as_array().unwrap();
        let mut kinds = std::collections::BTreeSet::new();
        for case in cases {
            let reason = indicator_reason_from_json(&case["reason"]);
            kinds.insert(level_text(reason.level()));
            let time = case["reason"]["new"]["admits_at_ms"]
                .as_i64()
                .map_or(String::new(), time_text);
            let expected = case["text"].as_str().unwrap().replace("{time}", &time);
            assert_eq!(indicator_reason_text(&reason), expected, "{}", case["name"]);
        }
        assert_eq!(kinds.len(), 6);
    }

    #[test]
    fn the_time_new_cards_come_again_is_the_tool_s_own() {
        let reason = IndicatorReason::BelowGood {
            minimum: IndicatorMinimum::Setting,
            minimum_minutes: 2.0,
            short: IndicatorReasonSum {
                due_minutes: 0.0,
                cutoff: 0.9,
                early_minutes: 0.0,
                total_minutes: 0.0,
            },
            new: IndicatorReasonNew::TargetUsed {
                admits_at_ms: Some(1_800_000_000_000),
            },
        };
        assert!(indicator_reason_text(&reason).contains(&time_text(1_800_000_000_000)));
    }

    #[test]
    fn status_says_where_the_efficiency_table_stands_and_what_it_estimates() {
        assert!(matches!(
            parse(&["efficiency-build"]).unwrap().command,
            Command::EfficiencyBuild { .. }
        ));
        let root = tempfile::tempdir().unwrap();
        let data = DataDir {
            data_dir: root.path().join("data"),
        };
        fixture_copy(&data.data_dir);
        handover_run(&data, 1_700_000_000_001).unwrap_or_else(|_| panic!("handover"));
        model_default_run(&data).unwrap_or_else(|_| panic!("model-default"));
        let mut session =
            session_open(&data, StoreOpenMode::ReadOnly).unwrap_or_else(|_| panic!("open"));
        // The program's recipe takes seconds in a release build; a small one stands in.
        let recipe = shuhari_core::efficiency::EfficiencyRecipe {
            deck_cards: 30,
            deck_days: 20,
            deck_new_per_day: 10,
            deck_new_days: 3,
            deck_seed: 777,
            sample_days: vec![1, 7, 19],
            cell_states_max: 2,
            cell_draw_seed: 6,
            cell_draw_share: 0.5,
            replicates: 1,
            replicate_seed: 11,
            horizon_days: 30,
        };
        session.efficiency_recipe_set(recipe.clone());
        let texts = |session: &mut Session| {
            let mut status = String::new();
            status_detail_text(
                &mut status,
                &session.status().unwrap_or_else(|_| panic!("status")),
            );
            let mut indicator = String::new();
            status_indicator_text(&mut indicator, session).unwrap_or_else(|_| panic!("indicator"));
            let line = |text: &str, start: &str| {
                text.lines()
                    .find(|line| line.trim_start().starts_with(start))
                    .unwrap_or_else(|| panic!("{start} in {text}"))
                    .to_string()
            };
            (
                line(&status, "efficiency table: "),
                line(&indicator, "efficiency of work not due"),
            )
        };
        let (absent, estimating) = texts(&mut session);
        // The command that builds it is named.
        assert!(absent.contains("efficiency-build"), "{absent}");
        let threads = std::num::NonZeroUsize::new(2).unwrap();
        session
            .efficiency_build(threads)
            .unwrap_or_else(|_| panic!("build"));
        let (ready, estimated) = texts(&mut session);
        assert!(
            ready != absent && !ready.contains("efficiency-build"),
            "{ready}"
        );
        assert_ne!(estimated, estimating);
        drop(session);
        // A new model: the table is for the one before, and the estimate waits for another.
        model_default_run(&data).unwrap_or_else(|_| panic!("model-default"));
        let mut session =
            session_open(&data, StoreOpenMode::ReadOnly).unwrap_or_else(|_| panic!("open"));
        session.efficiency_recipe_set(recipe.clone());
        let (stale, estimating_again) = texts(&mut session);
        assert!(
            stale != absent && stale != ready && stale.contains("efficiency-build"),
            "{stale}"
        );
        assert_ne!(estimating_again, estimated);
        // Above the table's range of thresholds: no estimate, and no build to run.
        drop(session);
        settings_run(
            &data,
            &SettingsChange {
                recall_threshold: Some(0.99),
                ..Default::default()
            },
        )
        .unwrap_or_else(|_| panic!("settings"));
        let mut session =
            session_open(&data, StoreOpenMode::ReadOnly).unwrap_or_else(|_| panic!("open"));
        session.efficiency_recipe_set(recipe);
        let (unsupported, unestimated) = texts(&mut session);
        assert!(
            ![&absent, &ready, &stale].contains(&&unsupported)
                && !unsupported.contains("efficiency-build"),
            "{unsupported}"
        );
        assert!(
            ![&estimating, &estimated, &estimating_again].contains(&&unestimated),
            "{unestimated}"
        );
        assert!(matches!(
            session.efficiency_build(threads),
            Err(Error::User(_))
        ));
    }

    #[test]
    fn a_figure_beside_a_limit_never_reads_on_its_other_side() {
        // Rounded as usual when that keeps it on its side.
        assert_eq!(figure_beside(1.94, 1, &[2.0]), "1.9");
        assert_eq!(figure_beside(2.0, 1, &[2.0]), "2.0");
        assert_eq!(figure_beside(2.06, 1, &[2.0, 30.0]), "2.1");
        assert_eq!(figure_beside(1.96, 1, &[]), "2.0");
        // Within a rounding of a limit: a decimal more.
        assert_eq!(figure_beside(1.96, 1, &[2.0]), "1.96");
        assert!(figure_beside(1.95, 1, &[2.0]).parse::<f64>().unwrap() < 2.0);
        assert_eq!(figure_beside(2.04, 1, &[2.0]), "2.04");
        assert_eq!(figure_beside(29.97, 1, &[2.0, 30.0]), "29.97");
        // Closer than the decimals added can show: towards its side.
        assert_eq!(figure_beside(1.999_999_9, 1, &[2.0]), "1.9999");
        assert_eq!(figure_beside(2.000_000_1, 1, &[2.0]), "2.0001");
        // A half is rounded up, as on Home.
        assert_eq!(figure_beside(3.25, 1, &[]), "3.3");
        assert_eq!(figure_beside(0.125, 2, &[]), "0.13");
    }

    #[test]
    fn a_count_of_cards_is_singular_for_one() {
        assert_eq!(cards_text(1), "1 card");
        assert_eq!(cards_text(0), "0 cards");
        assert_eq!(cards_text(41), "41 cards");
    }

    #[test]
    fn what_is_on_offer_reads_differently_for_cards_due_cards_not_due_both_neither_and_a_next_time()
    {
        let mut texts = Vec::new();
        for (on_offer, not_due) in [(41, 0), (0, 7), (41, 7), (0, 0)] {
            for next_ms in [Some(1_800_000_000_000), None] {
                texts.push((
                    on_offer,
                    not_due,
                    indicator_offer_text(on_offer, not_due, next_ms),
                ));
            }
        }
        for (index, (_, _, text)) in texts.iter().enumerate() {
            assert!(!text.is_empty());
            assert!(
                texts[index + 1..].iter().all(|(_, _, other)| other != text),
                "{texts:?}"
            );
        }
        // Each count on offer is said; with cards not due on offer, it never reads as nothing on offer.
        for (on_offer, not_due, text) in &texts {
            for count in [on_offer, not_due] {
                if *count > 0 {
                    assert!(text.contains(&cards_text(*count)), "{text}");
                }
            }
            if *not_due > 0 {
                assert_ne!(
                    text,
                    &texts.last().unwrap().2,
                    "cards not due on offer read differently from nothing"
                );
            }
        }
    }

    fn recipe_small() -> shuhari_core::efficiency::EfficiencyRecipe {
        shuhari_core::efficiency::EfficiencyRecipe {
            deck_cards: 30,
            deck_days: 20,
            deck_new_per_day: 10,
            deck_new_days: 3,
            deck_seed: 777,
            sample_days: vec![1, 7, 19],
            cell_states_max: 2,
            cell_draw_seed: 6,
            cell_draw_share: 0.5,
            replicates: 1,
            replicate_seed: 11,
            horizon_days: 30,
        }
    }

    #[test]
    fn a_change_of_model_or_settings_is_followed_by_the_table_built_for_them() {
        let root = tempfile::tempdir().unwrap();
        let data = DataDir {
            data_dir: root.path().join("data"),
        };
        fixture_copy(&data.data_dir);
        handover_run(&data, 1_700_000_000_001).unwrap_or_else(|_| panic!("handover"));
        model_default_run(&data).unwrap_or_else(|_| panic!("model-default"));
        let mut session =
            session_open(&data, StoreOpenMode::Existing).unwrap_or_else(|_| panic!("open"));
        session.efficiency_recipe_set(recipe_small());
        let status = |session: &mut Session| {
            session
                .efficiency_status()
                .unwrap_or_else(|_| panic!("status"))
                .status
        };
        assert_eq!(
            status(&mut session),
            EfficiencyStatus::NotReady(EfficiencyNotReady::Absent)
        );
        efficiency_follow(&mut session).unwrap_or_else(|_| panic!("follow"));
        assert!(matches!(
            status(&mut session),
            EfficiencyStatus::Ready { .. }
        ));
        // Ready: nothing to do.
        efficiency_follow(&mut session).unwrap_or_else(|_| panic!("follow"));
        let change = |session: &mut Session, change: SettingsChange| {
            session
                .settings_set(&change)
                .unwrap_or_else(|_| panic!("settings"));
        };
        change(
            &mut session,
            SettingsChange {
                reshow_gap_ms: Some(61_000),
                ..Default::default()
            },
        );
        assert!(matches!(
            status(&mut session),
            EfficiencyStatus::NotReady(EfficiencyNotReady::Stale { .. })
        ));
        efficiency_follow(&mut session).unwrap_or_else(|_| panic!("follow"));
        assert!(matches!(
            status(&mut session),
            EfficiencyStatus::Ready { .. }
        ));
        // None can be built: said, and nothing built.
        change(
            &mut session,
            SettingsChange {
                recall_threshold: Some(0.99),
                ..Default::default()
            },
        );
        efficiency_follow(&mut session).unwrap_or_else(|_| panic!("follow"));
        assert!(matches!(
            status(&mut session),
            EfficiencyStatus::NotReady(EfficiencyNotReady::Unsupported { .. })
        ));
    }

    #[test]
    fn review_once_reviews_below_a_good_time_too() {
        let root = tempfile::tempdir().unwrap();
        let data = DataDir {
            data_dir: root.path().join("data"),
        };
        fixture_copy(&data.data_dir);
        handover_run(&data, 1_700_000_000_001).unwrap_or_else(|_| panic!("handover"));
        model_default_run(&data).unwrap_or_else(|_| panic!("model-default"));
        let mut session =
            session_open(&data, StoreOpenMode::ReadOnly).unwrap_or_else(|_| panic!("open"));
        let indicator = session
            .peek(SchedulerAsk::Next, IndicatorMinimum::Setting)
            .unwrap_or_else(|_| panic!("peek"))
            .indicator
            .unwrap();
        drop(session);
        let count = || {
            store_open(&data, StoreOpenMode::ReadOnly)
                .unwrap_or_else(|_| panic!("open"))
                .events()
                .unwrap()
                .len()
        };
        let before = count();
        review_once_run(&data, RevealArg::Show, Some(3), SchedulerAsk::Next, false)
            .unwrap_or_else(|_| panic!("review-once"));
        assert!(!indicator.level.good_or_better(), "{:?}", indicator.level);
        assert_eq!(count() - before, 1, "the review is written");
    }

    #[test]
    fn every_level_reads_differently_with_its_number() {
        let levels = [
            IndicatorLevel::WorkNow,
            IndicatorLevel::GoodTime,
            IndicatorLevel::TakeItOrLeaveIt,
            IndicatorLevel::TimeToBurn,
            IndicatorLevel::Stop,
            IndicatorLevel::BelowGood,
        ];
        let mut texts: Vec<String> = levels
            .iter()
            .map(|level| level_numbered_text(*level))
            .collect();
        texts.sort();
        texts.dedup();
        assert_eq!(texts.len(), levels.len());
    }
}
