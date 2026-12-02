//! Deck import: an Anki deck package (`anki_package`) merged into the collection in force (the latest import's snapshot, `anki_index`), the result stored as a new whole snapshot and recorded as an ordinary `import` event with its own part (`event::EventDeckImport`). The index, rendering, sync and every other device take it as any import: an older build reads it as one and gets the same cards.
//!
//! **The merge**, decided rule by rule; a refusal names what clashed and changes nothing:
//!
//! - **Decks.** Only the package's decks that are the home deck of one of its cards take part. Each maps to the collection's deck of the same name, compared as Anki's `unicase` collation compares; a filtered deck on either side is refused. A deck the collection lacks is created, from the package's row, only if a card is added to it, with its missing ancestors; it keeps the package's id when that id is free in the collection and was never handed over, and otherwise takes the smallest id above every deck id of the collection and every deck ever handed over. Every deck created is handed over (`Store::deck_import_commit`), since it exists nowhere else; a deck that existed keeps its handover state.
//! - **Note types** used by the package's notes: absent from the collection, inserted, renamed as Anki renames (a `+` appended until free) when the name is taken; present with the same field names in the same order and as many templates, replaced by the package's when its name, config, fields or templates differ, keeping the collection's name when the package's is another note type's; present otherwise, refused.
//! - **Notes** match by guid. A matched note keeps its id and takes the package's row (fields, tags, sort field, checksum, `mod`, `usn`) when its fields or tags differ; a different note type is refused. A new guid is inserted with the package's id, refused when that id is another note's.
//! - **Cards** match by (note guid, `ord`). A matched card is left exactly as it is. A new one is inserted with the package's id (refused when taken), in its mapped deck, as a new card: `type` and `queue` 0, `due` the package's when the package has it new, else one past the highest `due` of the new cards before it, scheduling columns 0, `usn` −1. The package's own revlog is not imported.
//! - **Removal.** A card of a mapped deck that existed, with no counterpart in the package, is missing from the package; it is deleted with `remove_missing`, and then a note left with no card too. The plan always lists them.
//! - **Untouched:** the revlog row for row, graves, `col`, `config`, `deck_config`, tags, and every deck, note, card and note type the package does not touch, byte for byte.
//! - **Media.** The previous import's manifest (an empty one when it has none) plus the package's files; a name held with other content is refused. Referenced and missing names are worked out again over every card of the merged collection, and skipped entries carried over.
//!
//! A store with no import merges into the package's own collection with every row of its notes, cards, revlog, decks, note types, fields, templates and graves deleted, so a deck package can be the first thing imported.
//!
//! **Known limits**, not defects: the merged collection is not guaranteed to be a file Anki would take back as it is (the sort field of other notes after a note type's sort field changes, the `tags` table, deck-config ids a created deck names that `deck_config` may lack: Shuhari reads none of them); a store whose first import is a deck package has no `Default` deck; and adding cards to a deck changes how its existing cards' answers stand among the deck's (`guessable`).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;

use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension, params};
use unicase::UniCase;

use crate::anki_package::{AnkiPackage, PackageLimits, package_read};
use crate::anki_read::{
    ANKI_CARD_KIND_NEW, ANKI_SCHEMA_18, ANKI_SCHEMA_SUPPORTED, AnkiCard, AnkiCollection,
    AnkiContent, AnkiDeck, AnkiDeckKind, AnkiNote, AnkiNotetype, collation_unicase_register,
    sqlite_open_immutable,
};
use crate::anki_render::{AnkiCardsRendered, AnkiListingRenderer, anki_cards_render};
use crate::anki_snapshot::{
    SnapshotCopy, SnapshotStored, snapshot_open, snapshot_path, snapshot_store,
};
use crate::error::io_error;
use crate::event::{EventDeckImport, EventDeckImportDeck, EventExtra};
use crate::event_ledger::EventLedger;
use crate::media::{
    MediaImported, MediaManifestEntry, MediaSkipped, media_blob_held, media_blob_persist,
    media_manifest_bytes, media_manifest_of, media_manifest_read, media_manifest_write,
};
use crate::store::{AnkiImportPrepared, StorePaths, dir_sync, file_temp};
use crate::{Error, ErrorUser};

/// The import a deck import merges into, and what of the log the plan depends on, as they stood when the plan was made; the commit refuses if they changed meanwhile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeckImportBase {
    /// None when the store has no import.
    pub(crate) import: Option<DeckImportBaseImport>,
    /// Every deck ever handed over.
    pub(crate) decks_handed_over: BTreeSet<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DeckImportBaseImport {
    pub(crate) event_id: String,
    pub(crate) snapshot_sha256: String,
    pub(crate) media_manifest_sha256: Option<String>,
}

impl DeckImportBase {
    /// The import in force in `ledger` (the latest in fold order) and the decks it has handed over.
    pub(crate) fn of(ledger: &EventLedger) -> DeckImportBase {
        DeckImportBase {
            import: ledger.import_latest().map(|import| DeckImportBaseImport {
                event_id: import.event_id.clone(),
                snapshot_sha256: import.payload.snapshot_sha256.clone(),
                media_manifest_sha256: import.payload.media_manifest_sha256.clone(),
            }),
            decks_handed_over: ledger.handovers.keys().copied().collect(),
        }
    }

    pub fn import_event_id(&self) -> Option<&str> {
        self.import.as_ref().map(|import| import.event_id.as_str())
    }
}

/// A deck import in the log that was merged into another collection than the one in force just before it in the fold: what the import before it brought is not in force. It happens when two devices import before seeing each other's imports, or a clock puts an import between a deck import and its base.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeckImportStale {
    pub event_id: String,
    /// The import it was merged into; None for one merged into nothing.
    pub base_event_id: Option<String>,
    /// The import just before it in the fold, whose collection is not in it; None when it is the first.
    pub previous_event_id: Option<String>,
}

impl std::fmt::Display for DeckImportStale {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let named = |id: &Option<String>| match id {
            Some(id) => format!("import {id}"),
            None => "no import".to_string(),
        };
        write!(
            f,
            "deck import {} was merged into an older collection ({}) than the one before it ({}); what {} brought is not in force",
            self.event_id,
            named(&self.base_event_id),
            named(&self.previous_event_id),
            named(&self.previous_event_id)
        )
    }
}

/// Every deck import of the ledger whose recorded base is not the import just before it in fold order, in fold order.
pub fn deck_imports_stale(ledger: &EventLedger) -> Vec<DeckImportStale> {
    let mut stale = Vec::new();
    let mut previous: Option<&str> = None;
    for import in &ledger.imports {
        if let Some(deck) = &import.payload.deck_import
            && deck.base_import_event_id.as_deref() != previous
        {
            stale.push(DeckImportStale {
                event_id: import.event_id.clone(),
                base_event_id: deck.base_import_event_id.clone(),
                previous_event_id: previous.map(str::to_string),
            });
        }
        previous = Some(&import.event_id);
    }
    stale
}

/// How a deck import runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeckImportOptions {
    /// Delete the cards of the merged decks that the package does not hold (`DeckImportPlan::cards_missing`).
    pub remove_missing: bool,
    pub limits: PackageLimits,
}

/// One package deck that is the home deck of a package card, and where it goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeckImportPlanDeck {
    pub package_deck_id: i64,
    /// The collection's deck it maps to; None for a deck the collection lacks that no card is added to, which is not created.
    pub deck_id: Option<i64>,
    /// As Anki shows it: the collection's name for a deck that exists, the name it is created with otherwise.
    pub name: String,
    pub created: bool,
    /// Whether Shuhari schedules it: handed over before, or created (and so handed over) by this import.
    pub handed_over: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeckImportPlanNotetype {
    pub id: i64,
    /// Its name in the merged collection.
    pub name: String,
    /// The package's name, when another note type has it and so it is not the one used.
    pub package_name_unused: Option<String>,
    /// Cards of the collection outside the package that use it.
    pub cards_other: u64,
}

/// A card of a merged deck with no counterpart in the package.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeckImportCardMissing {
    pub card_id: i64,
    pub deck_id: i64,
    /// The question as plain text on one line, or the note's sort field when the question has none (`anki_render::AnkiListingRenderer::question_text`).
    pub question: String,
}

/// How many of the cards missing from a package a listing for people shows (`DeckImportPlan::cards_missing_listed`); the rest are counted.
pub const DECK_IMPORT_MISSING_LISTED: usize = 20;
/// How much of a card's question such a listing shows (`DeckImportCardMissing::question_short`).
pub const DECK_IMPORT_QUESTION_CHARS: usize = 60;

impl DeckImportCardMissing {
    /// The question cut to `DECK_IMPORT_QUESTION_CHARS` characters, with `…` where it was cut.
    pub fn question_short(&self) -> String {
        let mut question: String = self
            .question
            .chars()
            .take(DECK_IMPORT_QUESTION_CHARS)
            .collect();
        if question.chars().count() < self.question.chars().count() {
            question.push('…');
        }
        question
    }
}

/// What a deck import does, or would do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeckImportPlan {
    pub package_file_name: String,
    pub package_sha256: String,
    pub base_import_event_id: Option<String>,
    pub remove_missing: bool,
    /// By package deck id.
    pub decks: Vec<DeckImportPlanDeck>,
    pub notetypes_added: Vec<DeckImportPlanNotetype>,
    pub notetypes_changed: Vec<DeckImportPlanNotetype>,
    pub notes_added: u64,
    pub notes_changed: u64,
    pub notes_removed: u64,
    pub cards_added: u64,
    /// Every card missing from the package, by id; removed with `remove_missing`, kept otherwise.
    pub cards_missing: Vec<DeckImportCardMissing>,
    pub cards_removed: u64,
    /// Cards outside the package that change between renderable and not, because a note type was replaced.
    pub cards_support_changed: u64,
    /// Media names the package adds to the collection's.
    pub media_added: u64,
    /// The package's own revlog rows, which a deck import does not import.
    pub revlog_not_imported: u64,
}

impl DeckImportPlan {
    /// Whether the import would change nothing: no deck created, no note type, note or card added, changed or removed, no media name added.
    pub fn changes_nothing(&self) -> bool {
        self.decks.iter().all(|deck| !deck.created)
            && self.notetypes_added.is_empty()
            && self.notetypes_changed.is_empty()
            && self.notes_added == 0
            && self.notes_changed == 0
            && self.notes_removed == 0
            && self.cards_added == 0
            && self.cards_removed == 0
            && self.media_added == 0
    }

    /// The cards missing from the package that a listing for people shows, and how many more there are.
    pub fn cards_missing_listed(&self) -> (&[DeckImportCardMissing], usize) {
        let listed =
            &self.cards_missing[..self.cards_missing.len().min(DECK_IMPORT_MISSING_LISTED)];
        (listed, self.cards_missing.len() - listed.len())
    }
}

/// A deck import's slow part done: the package read and checked, the plan made and, when it changes anything, the merged collection built in a scratch file. Nothing of the store has been written; dropping it leaves nothing behind.
pub struct DeckImportPrepared {
    pub(crate) base: DeckImportBase,
    pub(crate) package: AnkiPackage,
    pub plan: DeckImportPlan,
    pub(crate) limits: PackageLimits,
    pub(crate) merged: Option<DeckImportMerged>,
}

pub(crate) struct DeckImportMerged {
    copy: SnapshotCopy,
    content: AnkiContent,
    rendered: AnkiCardsRendered,
    media: Vec<MediaManifestEntry>,
    media_skipped: Vec<MediaSkipped>,
    /// Indexes into the package's media of the files it adds.
    media_added: Vec<usize>,
    created: Vec<i64>,
    part: EventDeckImport,
}

/// A deck import's files stored (the merged snapshot, the media it adds, the new manifest), ready to record (`Store::deck_import_commit`). What is stored is content-addressed: dropping this records nothing, and leaves files merely unused.
pub struct DeckImportStored {
    pub(crate) base: DeckImportBase,
    pub(crate) prepared: AnkiImportPrepared,
    pub(crate) part: EventDeckImport,
    pub(crate) created: Vec<i64>,
    pub plan: DeckImportPlan,
}

fn clash(detail: String) -> Error {
    ErrorUser::DeckImportClash { detail }.into()
}

/// A failure of the merge's SQL: a constraint of the collection's schema the package breaks is the package's clash, the rest are failures as usual.
fn merge_sql(error: rusqlite::Error) -> Error {
    if error.sqlite_error_code() == Some(rusqlite::ErrorCode::ConstraintViolation) {
        clash(format!(
            "the merged collection breaks a rule of Anki's schema ({error})"
        ))
    } else {
        error.into()
    }
}

/// Every cell of the rows of `table` matching `filter`, in the order of `columns`.
fn rows_raw(
    connection: &Connection,
    table: &str,
    columns: &[&str],
    filter: &str,
    key: i64,
) -> Result<Vec<Vec<Value>>, Error> {
    let mut statement = connection.prepare(&format!(
        "SELECT {} FROM {table} WHERE {filter}",
        columns.join(", ")
    ))?;
    let rows = statement
        .query_map([key], |row| {
            (0..columns.len())
                .map(|index| row.get::<_, Value>(index))
                .collect::<rusqlite::Result<Vec<Value>>>()
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

fn row_insert(
    connection: &Connection,
    table: &str,
    columns: &[&str],
    row: &[Value],
) -> Result<(), Error> {
    let marks = vec!["?"; columns.len()].join(", ");
    connection
        .execute(
            &format!(
                "INSERT INTO {table} ({}) VALUES ({marks})",
                columns.join(", ")
            ),
            rusqlite::params_from_iter(row),
        )
        .map_err(merge_sql)?;
    Ok(())
}

const NOTE_COLUMNS: [&str; 11] = [
    "id", "guid", "mid", "mod", "usn", "tags", "flds", "sfld", "csum", "flags", "data",
];
const DECK_COLUMNS: [&str; 6] = ["id", "name", "mtime_secs", "usn", "common", "kind"];
const NOTETYPE_COLUMNS: [&str; 5] = ["id", "name", "mtime_secs", "usn", "config"];
const FIELD_COLUMNS: [&str; 4] = ["ntid", "ord", "name", "config"];
const TEMPLATE_COLUMNS: [&str; 6] = ["ntid", "ord", "name", "mtime_secs", "usn", "config"];

/// A note type as compared for "differs": its name, config, and its fields' and templates' names and configs in `ord` order.
#[derive(Debug, PartialEq)]
struct NotetypeRaw {
    name: Value,
    config: Value,
    fields: Vec<Vec<Value>>,
    templates: Vec<Vec<Value>>,
}

fn notetype_raw(connection: &Connection, id: i64) -> Result<NotetypeRaw, Error> {
    let row = rows_raw(connection, "notetypes", &["name", "config"], "id = ?1", id)?
        .pop()
        .ok_or_else(|| Error::Internal(format!("note type {id} has no row")))?;
    let mut row = row.into_iter();
    Ok(NotetypeRaw {
        name: row.next().unwrap_or(Value::Null),
        config: row.next().unwrap_or(Value::Null),
        fields: rows_raw(
            connection,
            "fields",
            &["ord", "name", "config"],
            "ntid = ?1 ORDER BY ord",
            id,
        )?,
        templates: rows_raw(
            connection,
            "templates",
            &["ord", "name", "config"],
            "ntid = ?1 ORDER BY ord",
            id,
        )?,
    })
}

/// Opens a scratch collection for writing, with Anki's collation.
fn collection_open_write(path: &Path) -> Result<Connection, Error> {
    let connection = Connection::open(path)?;
    collation_unicase_register(&connection)?;
    Ok(connection)
}

/// The base of a store with no import: an empty collection of schema 18, built from the core's own layout (`anki_read::ANKI_SCHEMA_18`) with one `col` row, so that nothing of the package but what the merge takes from it (its schema, other tables, other rows) reaches a snapshot. The package's `crt`, the day its scheduling counts from, is kept.
fn base_empty(paths: &StorePaths, package: &AnkiPackage) -> Result<tempfile::TempPath, Error> {
    let crt: i64 = {
        let source = sqlite_open_immutable(package.collection_path())?;
        match source.query_row("SELECT crt FROM col", [], |row| row.get::<_, Value>(0))? {
            Value::Integer(crt) => crt,
            other => {
                return Err(ErrorUser::PackageInvalid {
                    path: package.path(),
                    detail: format!("its col.crt holds {other:?} where Anki writes an integer"),
                }
                .into());
            }
        }
    };
    let file = file_temp(paths, "deck-base-", ".anki2")?.into_temp_path();
    let connection = collection_open_write(&file)?;
    connection.execute_batch(ANKI_SCHEMA_18)?;
    connection.execute(
        "INSERT INTO col (id, crt, mod, scm, ver, dty, usn, ls, conf, models, decks, dconf, tags) VALUES (1, ?1, 0, 0, ?2, 0, 0, 0, '', '', '', '', '')",
        params![crt, ANKI_SCHEMA_SUPPORTED],
    )?;
    connection.close().map_err(|(_, error)| error)?;
    Ok(file)
}

/// The sort field of every note of a collection file, as text: Anki writes it as text or, for a number, as an integer.
fn sort_fields(path: &Path) -> Result<HashMap<i64, String>, Error> {
    let connection = sqlite_open_immutable(path)?;
    let mut statement = connection.prepare("SELECT id, sfld FROM notes")?;
    let rows = statement
        .query_map([], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, Value>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows
        .into_iter()
        .filter_map(|(id, value)| match value {
            Value::Text(text) => Some((id, text)),
            Value::Integer(number) => Some((id, number.to_string())),
            Value::Real(number) => Some((id, number.to_string())),
            Value::Null | Value::Blob(_) => None,
        })
        .collect())
}

/// Reads the package at `package_path` and plans its merge into `base`, building the merged collection when the plan changes anything. Touches nothing of the store at `paths` but scratch files, so it can run without the store's lock; a preview is this alone.
pub fn deck_import_prepare(
    paths: &StorePaths,
    base: DeckImportBase,
    package_path: &Path,
    options: &DeckImportOptions,
) -> Result<DeckImportPrepared, Error> {
    let package = package_read(paths, package_path, &options.limits)?;
    // The base collection as a scratch file, and its media manifest.
    let (base_file, base_snapshot, previous) = match &base.import {
        Some(import) => {
            let snapshot = snapshot_open(paths, &import.snapshot_sha256)?;
            let previous = match &import.media_manifest_sha256 {
                Some(sha256) => Some(media_manifest_read(paths, sha256)?),
                None => None,
            };
            (None, Some(snapshot), previous)
        }
        None => (Some(base_empty(paths, &package)?), None, None),
    };
    let base_path: &Path = match (&base_file, &base_snapshot) {
        (Some(file), _) => file,
        (None, Some(snapshot)) => snapshot.path(),
        (None, None) => return Err(Error::Internal("no base collection".to_string())),
    };
    let base_content = AnkiCollection::open(base_path)?.content()?;
    let base_sort_fields = sort_fields(base_path)?;
    let merged_file = file_temp(paths, "deck-merged-", ".anki2")?.into_temp_path();
    std::fs::copy(base_path, &merged_file).map_err(io_error(&merged_file))?;
    drop(base_snapshot);
    drop(base_file);

    let mut merge = Merge::new(
        &base,
        &package,
        &base_content,
        &base_sort_fields,
        options,
        previous,
    );
    merge.plan_make()?;
    {
        let mut connection = collection_open_write(&merged_file)?;
        let source = sqlite_open_immutable(package.collection_path())?;
        collation_unicase_register(&source)?;
        merge.notetypes_differ(&connection, &source)?;
        if merge.plan.changes_nothing() {
            drop(source);
            connection.close().map_err(|(_, error)| error)?;
            let plan = merge.plan;
            return Ok(DeckImportPrepared {
                base,
                package,
                plan,
                limits: options.limits,
                merged: None,
            });
        }
        merge.apply(&mut connection, &source)?;
        connection.close().map_err(|(_, error)| error)?;
    }
    let copy = SnapshotCopy::of_scratch(
        merged_file,
        package.source_path.clone(),
        package.source_path_canonical.clone(),
        &package.path(),
    )?;
    // What every device will read from the snapshot: read back from it, never kept from the merge.
    let content = AnkiCollection::open(copy.path())?.content()?;
    let rendered = anki_cards_render(&content);
    merge.support_count(&rendered);
    let (plan, merged_parts) = merge.finish();
    let part = EventDeckImport {
        package_file_name: package.file_name.clone(),
        package_sha256: package.sha256.clone(),
        package_format: i64::from(package.format),
        base_import_event_id: base.import_event_id().map(str::to_string),
        remove_missing: options.remove_missing,
        decks: plan
            .decks
            .iter()
            .filter_map(|deck| {
                Some(EventDeckImportDeck {
                    package_deck_id: deck.package_deck_id,
                    deck_id: deck.deck_id?,
                    deck_name: deck.name.clone(),
                    created: deck.created,
                    extra: EventExtra::default(),
                })
            })
            .collect(),
        notes_added: plan.notes_added,
        notes_changed: plan.notes_changed,
        notes_removed: plan.notes_removed,
        cards_added: plan.cards_added,
        cards_removed: plan.cards_removed,
        notetypes_added: plan.notetypes_added.len() as u64,
        notetypes_changed: plan.notetypes_changed.len() as u64,
        extra: EventExtra::default(),
    };
    Ok(DeckImportPrepared {
        base,
        package,
        plan,
        limits: options.limits,
        merged: Some(DeckImportMerged {
            copy,
            content,
            rendered,
            media: merged_parts.media,
            media_skipped: merged_parts.media_skipped,
            media_added: merged_parts.media_added,
            created: merged_parts.created,
            part,
        }),
    })
}

/// Stores what a prepared deck import adds to the store: the merged snapshot, the media files the store lacks, and the new manifest. Takes the store's paths only, so it can run without the store's lock. Refused for an import that changes nothing, which has nothing to store.
pub fn deck_import_store(
    paths: &StorePaths,
    prepared: DeckImportPrepared,
) -> Result<DeckImportStored, Error> {
    let DeckImportPrepared {
        base,
        package,
        plan,
        limits,
        merged,
    } = prepared;
    let merged = merged.ok_or_else(|| {
        Error::Internal("a deck import that changes nothing has nothing to store".to_string())
    })?;
    // What other devices could never fetch is refused before anything is stored, but for the compressed snapshot, whose size is known once it is.
    let too_large = |what: &str, size: u64, max: u64| -> Result<(), Error> {
        if size > max {
            return Err(ErrorUser::DeckImportTooLarge {
                what: what.to_string(),
                size,
                max,
            }
            .into());
        }
        Ok(())
    };
    let uncompressed = std::fs::metadata(merged.copy.path())
        .map_err(io_error(merged.copy.path()))?
        .len();
    too_large(
        "collection, decompressed",
        uncompressed,
        limits.snapshot_uncompressed_max,
    )?;
    let manifest = media_manifest_of(merged.media, &merged.rendered.media, merged.media_skipped);
    too_large(
        "media manifest",
        media_manifest_bytes(&manifest)?.len() as u64,
        limits.manifest_bytes_max,
    )?;
    let snapshot = snapshot_store(paths, &merged.copy)?;
    let stored = snapshot_path(paths, &merged.copy.sha256);
    let compressed = std::fs::metadata(&stored).map_err(io_error(&stored))?.len();
    if let Err(error) = too_large("snapshot", compressed, limits.snapshot_bytes_max) {
        // Stored for nothing: no import will name it. One held before is another import's, and stays.
        if snapshot != SnapshotStored::Existing {
            std::fs::remove_file(&stored).map_err(io_error(&stored))?;
        }
        return Err(error);
    }
    let mut stored_new = 0;
    let mut package_media: Vec<Option<_>> = package.media.into_iter().map(Some).collect();
    for index in &merged.media_added {
        let media = package_media[*index]
            .take()
            .ok_or_else(|| Error::Internal(format!("media file {index} is added twice")))?;
        if !media_blob_held(paths, &media.sha256, media.size)? {
            media_blob_persist(paths, media.file, &media.sha256)?;
            stored_new += 1;
        }
    }
    if stored_new > 0 {
        dir_sync(&paths.media)?;
    }
    let manifest_sha256 = media_manifest_write(paths, &manifest)?;
    Ok(DeckImportStored {
        base,
        prepared: AnkiImportPrepared {
            source_path: package.source_path,
            source_path_canonical: package.source_path_canonical.clone(),
            snapshot_sha256: merged.copy.sha256.clone(),
            content: merged.content,
            snapshot,
            rendered: merged.rendered,
            media: MediaImported {
                dir_present: true,
                manifest_sha256,
                manifest,
                stored_new,
            },
            media_dir: package.source_path_canonical,
        },
        part: merged.part,
        created: merged.created,
        plan,
    })
}

/// What becomes of one package note.
#[derive(Clone, Copy, Debug)]
enum NoteFate {
    /// Matched to this collection note, which keeps its row.
    Kept(i64),
    /// Matched to this collection note, which takes the package's row.
    Changed(i64),
    /// Inserted with the package's id.
    Added,
}

impl NoteFate {
    fn note_id(self, package_id: i64) -> i64 {
        match self {
            NoteFate::Kept(id) | NoteFate::Changed(id) => id,
            NoteFate::Added => package_id,
        }
    }
}

/// The note type names of the merged collection as a merge decides them, compared as Anki's `unicase` collation compares them.
struct NotetypeNames {
    by_name: HashMap<UniCase<String>, i64>,
    by_id: HashMap<i64, String>,
}

impl NotetypeNames {
    fn new(content: &AnkiContent) -> NotetypeNames {
        NotetypeNames {
            by_name: content
                .notetypes
                .iter()
                .map(|notetype| (UniCase::new(notetype.name.clone()), notetype.id))
                .collect(),
            by_id: content
                .notetypes
                .iter()
                .map(|notetype| (notetype.id, notetype.name.clone()))
                .collect(),
        }
    }

    /// Whether a note type other than `id` has `name`.
    fn taken(&self, id: i64, name: &str) -> bool {
        self.by_name
            .get(&UniCase::new(name.to_string()))
            .is_some_and(|other| *other != id)
    }

    fn set(&mut self, id: i64, name: &str) {
        if let Some(old) = self.by_id.insert(id, name.to_string()) {
            self.by_name.remove(&UniCase::new(old));
        }
        self.by_name.insert(UniCase::new(name.to_string()), id);
    }
}

/// What becomes of one package note type.
#[derive(Clone, Debug)]
enum NotetypeFate {
    Kept,
    /// Replaced by the package's, under this name.
    Changed(String),
    /// Inserted under this name.
    Added(String),
}

/// A deck to create: the package's deck, its id and name in the collection.
#[derive(Clone, Debug)]
struct DeckCreated {
    package_id: i64,
    id: i64,
    /// As stored, components separated by 0x1f.
    name: String,
}

struct MergedParts {
    media: Vec<MediaManifestEntry>,
    media_skipped: Vec<MediaSkipped>,
    media_added: Vec<usize>,
    created: Vec<i64>,
}

/// The merge worked out from the base's and the package's content, then applied to a copy of the base.
struct Merge<'a> {
    base: &'a DeckImportBase,
    package: &'a AnkiPackage,
    base_content: &'a AnkiContent,
    base_sort_fields: &'a HashMap<i64, String>,
    options: &'a DeckImportOptions,
    previous_media: BTreeMap<String, MediaManifestEntry>,
    previous_skipped: Vec<MediaSkipped>,
    plan: DeckImportPlan,
    notes: BTreeMap<i64, NoteFate>,
    notetypes: BTreeMap<i64, NotetypeFate>,
    /// Package card ids to insert.
    cards_added: BTreeSet<i64>,
    /// Package deck id → collection deck id, for every deck mapped.
    deck_map: BTreeMap<i64, i64>,
    decks_created: Vec<DeckCreated>,
    cards_removed: BTreeSet<i64>,
    notes_removed: BTreeSet<i64>,
    media_added: Vec<usize>,
    /// Collection cards the package touches: matched or removed.
    cards_touched: HashSet<i64>,
}

impl<'a> Merge<'a> {
    fn new(
        base: &'a DeckImportBase,
        package: &'a AnkiPackage,
        base_content: &'a AnkiContent,
        base_sort_fields: &'a HashMap<i64, String>,
        options: &'a DeckImportOptions,
        previous: Option<crate::media::MediaManifest>,
    ) -> Merge<'a> {
        let (previous_media, previous_skipped) = match previous {
            Some(manifest) => (
                manifest
                    .media
                    .into_iter()
                    .map(|entry| (entry.name.clone(), entry))
                    .collect(),
                manifest.skipped,
            ),
            None => (BTreeMap::new(), Vec::new()),
        };
        Merge {
            base,
            package,
            base_content,
            base_sort_fields,
            options,
            previous_media,
            previous_skipped,
            plan: DeckImportPlan {
                package_file_name: package.file_name.clone(),
                package_sha256: package.sha256.clone(),
                base_import_event_id: base.import_event_id().map(str::to_string),
                remove_missing: options.remove_missing,
                decks: Vec::new(),
                notetypes_added: Vec::new(),
                notetypes_changed: Vec::new(),
                notes_added: 0,
                notes_changed: 0,
                notes_removed: 0,
                cards_added: 0,
                cards_missing: Vec::new(),
                cards_removed: 0,
                cards_support_changed: 0,
                media_added: 0,
                revlog_not_imported: package.content.revlog.len() as u64,
            },
            notes: BTreeMap::new(),
            notetypes: BTreeMap::new(),
            cards_added: BTreeSet::new(),
            deck_map: BTreeMap::new(),
            decks_created: Vec::new(),
            cards_removed: BTreeSet::new(),
            notes_removed: BTreeSet::new(),
            media_added: Vec::new(),
            cards_touched: HashSet::new(),
        }
    }

    fn plan_make(&mut self) -> Result<(), Error> {
        let package = &self.package.content;
        let base = self.base_content;
        // Notes, by guid.
        let mut base_by_guid: HashMap<&str, Vec<&AnkiNote>> = HashMap::new();
        for note in &base.notes {
            base_by_guid
                .entry(note.guid.as_str())
                .or_default()
                .push(note);
        }
        let base_note_ids: HashMap<i64, &AnkiNote> =
            base.notes.iter().map(|note| (note.id, note)).collect();
        for note in &package.notes {
            let fate = match base_by_guid.get(note.guid.as_str()).map(Vec::as_slice) {
                Some([held]) => {
                    if held.mid != note.mid {
                        return Err(clash(format!(
                            "the note of guid {:?} has note type {} in the collection and {} in the package",
                            note.guid, held.mid, note.mid
                        )));
                    }
                    if held.fields != note.fields || held.tags != note.tags {
                        NoteFate::Changed(held.id)
                    } else {
                        NoteFate::Kept(held.id)
                    }
                }
                Some(held) if held.len() > 1 => {
                    return Err(clash(format!(
                        "the guid {:?} of the package's note {} belongs to {} notes of the collection",
                        note.guid,
                        note.id,
                        held.len()
                    )));
                }
                _ => {
                    if let Some(held) = base_note_ids.get(&note.id) {
                        return Err(clash(format!(
                            "the package's note {} (guid {:?}) has the id of the collection's note of guid {:?}",
                            note.id, note.guid, held.guid
                        )));
                    }
                    NoteFate::Added
                }
            };
            self.notes.insert(note.id, fate);
        }

        // Cards, by (note guid, ord).
        let base_by_pair: HashMap<(i64, i64), &AnkiCard> = base
            .cards
            .iter()
            .map(|card| ((card.nid, card.ord), card))
            .collect();
        let base_card_ids: HashSet<i64> = base.cards.iter().map(|card| card.id).collect();
        let mut counterparts: HashSet<(i64, i64)> = HashSet::new();
        for card in &package.cards {
            let fate = self.notes[&card.nid];
            let nid = fate.note_id(card.nid);
            if !matches!(fate, NoteFate::Added)
                && let Some(held) = base_by_pair.get(&(nid, card.ord))
            {
                counterparts.insert((nid, card.ord));
                self.cards_touched.insert(held.id);
                continue;
            }
            if base_card_ids.contains(&card.id) {
                return Err(clash(format!(
                    "the package's card {} has the id of another card of the collection",
                    card.id
                )));
            }
            self.cards_added.insert(card.id);
        }

        self.decks_map()?;

        // Removal: the cards of the mapped decks that existed, with no counterpart.
        let existing: BTreeSet<i64> = self
            .plan
            .decks
            .iter()
            .filter(|deck| !deck.created)
            .filter_map(|deck| deck.deck_id)
            .collect();
        let base_notes: HashMap<i64, &AnkiNote> =
            base.notes.iter().map(|note| (note.id, note)).collect();
        let base_notetypes: HashMap<i64, &AnkiNotetype> = base
            .notetypes
            .iter()
            .map(|notetype| (notetype.id, notetype))
            .collect();
        let mut renderer = AnkiListingRenderer::new();
        for card in &base.cards {
            if existing.contains(&card.deck_home()) && !counterparts.contains(&(card.nid, card.ord))
            {
                let note = base_notes.get(&card.nid).copied();
                let notetype = note.and_then(|note| base_notetypes.get(&note.mid).copied());
                self.plan.cards_missing.push(DeckImportCardMissing {
                    card_id: card.id,
                    deck_id: card.deck_home(),
                    question: renderer.question_text(
                        card,
                        note,
                        notetype,
                        self.base_sort_fields.get(&card.nid).map(String::as_str),
                    ),
                });
                if self.options.remove_missing {
                    self.cards_removed.insert(card.id);
                    self.cards_touched.insert(card.id);
                }
            }
        }
        if self.options.remove_missing {
            let mut kept: HashSet<i64> = base
                .cards
                .iter()
                .filter(|card| !self.cards_removed.contains(&card.id))
                .map(|card| card.nid)
                .collect();
            for card in &package.cards {
                if self.cards_added.contains(&card.id) {
                    kept.insert(self.notes[&card.nid].note_id(card.nid));
                }
            }
            for card in &base.cards {
                if self.cards_removed.contains(&card.id) && !kept.contains(&card.nid) {
                    self.notes_removed.insert(card.nid);
                }
            }
        }

        self.notetypes_plan()?;

        // Media.
        for (index, media) in self.package.media.iter().enumerate() {
            match self.previous_media.get(&media.name) {
                Some(held) if held.sha256 == media.sha256 => {}
                Some(_) => {
                    return Err(clash(format!(
                        "the media file {:?} of the package differs from the collection's file of that name (a later version may rename one of them)",
                        media.name
                    )));
                }
                None => self.media_added.push(index),
            }
        }

        self.plan.notes_added = self
            .notes
            .values()
            .filter(|fate| matches!(fate, NoteFate::Added))
            .count() as u64;
        self.plan.notes_changed = self
            .notes
            .values()
            .filter(|fate| matches!(fate, NoteFate::Changed(_)))
            .count() as u64;
        self.plan.notes_removed = self.notes_removed.len() as u64;
        self.plan.cards_added = self.cards_added.len() as u64;
        self.plan.cards_removed = self.cards_removed.len() as u64;
        self.plan.media_added = self.media_added.len() as u64;
        Ok(())
    }

    /// Maps the package's home decks to the collection's, choosing which to create and their ids and names.
    fn decks_map(&mut self) -> Result<(), Error> {
        let package = &self.package.content;
        let base = self.base_content;
        let package_decks: HashMap<i64, &AnkiDeck> =
            package.decks.iter().map(|deck| (deck.id, deck)).collect();
        // Names compared as Anki's `unicase` collation compares them; each side's are unique so, as its schema requires.
        let base_by_name: HashMap<UniCase<&str>, &AnkiDeck> = base
            .decks
            .iter()
            .map(|deck| (UniCase::new(deck.name.as_str()), deck))
            .collect();
        let package_by_name: HashMap<UniCase<&str>, &AnkiDeck> = package
            .decks
            .iter()
            .map(|deck| (UniCase::new(deck.name.as_str()), deck))
            .collect();
        let base_named = |name: &str| base_by_name.get(&UniCase::new(name)).copied();
        let package_named = |name: &str| package_by_name.get(&UniCase::new(name)).copied();
        let homes: BTreeSet<i64> = package.cards.iter().map(AnkiCard::deck_home).collect();
        let adds_to: BTreeSet<i64> = package
            .cards
            .iter()
            .filter(|card| self.cards_added.contains(&card.id))
            .map(AnkiCard::deck_home)
            .collect();
        let filtered = |deck: &AnkiDeck, side: &str| -> Error {
            clash(format!(
                "the deck {:?} is a filtered deck in the {side}",
                deck.name_human()
            ))
        };
        // Package decks to create, with the ancestors each needs.
        let mut create: BTreeSet<i64> = BTreeSet::new();
        for home in &homes {
            let deck = package_decks[home];
            if deck.kind == AnkiDeckKind::Filtered {
                return Err(filtered(deck, "package"));
            }
            if let Some(held) = base_named(&deck.name) {
                if held.kind == AnkiDeckKind::Filtered {
                    return Err(filtered(held, "collection"));
                }
                continue;
            }
            if !adds_to.contains(home) {
                continue;
            }
            create.insert(deck.id);
            let components: Vec<&str> = deck.name.split('\u{1f}').collect();
            for end in 1..components.len() {
                let prefix = components[..end].join("\u{1f}");
                if let Some(held) = base_named(&prefix) {
                    if held.kind == AnkiDeckKind::Filtered {
                        return Err(filtered(held, "collection"));
                    }
                    continue;
                }
                let parent = package_named(&prefix).ok_or_else(|| {
                    clash(format!(
                        "the package has no deck {:?}, the parent of its deck {:?}",
                        prefix.replace('\u{1f}', "::"),
                        deck.name_human()
                    ))
                })?;
                if parent.kind == AnkiDeckKind::Filtered {
                    return Err(filtered(parent, "package"));
                }
                create.insert(parent.id);
            }
        }
        // Ids: the package's where free and never handed over, then fresh ones above every id there is.
        let base_ids: BTreeSet<i64> = base.decks.iter().map(|deck| deck.id).collect();
        let mut chosen: BTreeMap<i64, i64> = BTreeMap::new();
        for id in &create {
            if !base_ids.contains(id) && !self.base.decks_handed_over.contains(id) {
                chosen.insert(*id, *id);
            }
        }
        let fresh: Vec<i64> = create
            .iter()
            .filter(|id| !chosen.contains_key(id))
            .copied()
            .collect();
        if !fresh.is_empty() {
            let above = base_ids
                .iter()
                .chain(&self.base.decks_handed_over)
                .chain(chosen.values())
                .copied()
                .max()
                .unwrap_or(0);
            for (offset, id) in (1_i64..).zip(fresh) {
                let next = above.checked_add(offset).ok_or_else(|| {
                    clash(format!(
                        "a deck must be created with a new id, and the collection already has a deck id as high as ids go ({above})"
                    ))
                })?;
                chosen.insert(id, next);
            }
        }
        // Names: parents first, each under its parent's name in the collection.
        let mut order: Vec<&AnkiDeck> = create.iter().map(|id| package_decks[id]).collect();
        order.sort_by_key(|deck| (deck.name.matches('\u{1f}').count(), deck.id));
        let mut names: BTreeMap<i64, String> = BTreeMap::new();
        for deck in order {
            let (parent, last) = match deck.name.rsplit_once('\u{1f}') {
                Some((parent, last)) => (Some(parent), last),
                None => (None, deck.name.as_str()),
            };
            let name = match parent {
                None => last.to_string(),
                Some(parent) => {
                    let parent_name = match base_named(parent) {
                        Some(held) => held.name.clone(),
                        None => {
                            let parent_id =
                                package_named(parent).map(|deck| deck.id).ok_or_else(|| {
                                    Error::Internal(format!("no parent deck {parent:?}"))
                                })?;
                            names.get(&parent_id).cloned().ok_or_else(|| {
                                Error::Internal(format!("parent deck {parent:?} not named"))
                            })?
                        }
                    };
                    format!("{parent_name}\u{1f}{last}")
                }
            };
            names.insert(deck.id, name.clone());
            self.decks_created.push(DeckCreated {
                package_id: deck.id,
                id: chosen[&deck.id],
                name,
            });
        }
        self.decks_created.sort_by_key(|deck| deck.id);
        let created_by_package: HashMap<i64, DeckCreated> = self
            .decks_created
            .iter()
            .map(|created| (created.package_id, created.clone()))
            .collect();
        // The plan's decks: every home deck, and every ancestor created.
        let mut listed: BTreeSet<i64> = homes.clone();
        listed.extend(&create);
        for package_id in listed {
            let deck = package_decks[&package_id];
            let entry = if let Some(created) = created_by_package.get(&package_id) {
                DeckImportPlanDeck {
                    package_deck_id: package_id,
                    deck_id: Some(created.id),
                    name: created.name.replace('\u{1f}', "::"),
                    created: true,
                    handed_over: true,
                }
            } else if let Some(held) = base_named(&deck.name) {
                DeckImportPlanDeck {
                    package_deck_id: package_id,
                    deck_id: Some(held.id),
                    name: held.name_human(),
                    created: false,
                    handed_over: self.base.decks_handed_over.contains(&held.id),
                }
            } else {
                DeckImportPlanDeck {
                    package_deck_id: package_id,
                    deck_id: None,
                    name: deck.name_human(),
                    created: false,
                    handed_over: false,
                }
            };
            if let Some(id) = entry.deck_id {
                self.deck_map.insert(package_id, id);
            }
            self.plan.decks.push(entry);
        }
        Ok(())
    }

    /// Decides each note type the package's notes use: kept, replaced or added, and under which name.
    fn notetypes_plan(&mut self) -> Result<(), Error> {
        let package = &self.package.content;
        let base = self.base_content;
        let used: BTreeSet<i64> = package.notes.iter().map(|note| note.mid).collect();
        let package_notetypes: HashMap<i64, &AnkiNotetype> = package
            .notetypes
            .iter()
            .map(|notetype| (notetype.id, notetype))
            .collect();
        // The names in the merged collection so far, by note type id.
        let mut names = NotetypeNames::new(base);
        let base_notetypes: HashMap<i64, &AnkiNotetype> = base
            .notetypes
            .iter()
            .map(|notetype| (notetype.id, notetype))
            .collect();
        for id in used {
            let incoming = package_notetypes[&id];
            match base_notetypes.get(&id) {
                Some(held) => {
                    let names_of = |notetype: &AnkiNotetype| -> Vec<String> {
                        notetype
                            .fields
                            .iter()
                            .map(|field| field.name.clone())
                            .collect()
                    };
                    if names_of(held) != names_of(incoming)
                        || held.templates.len() != incoming.templates.len()
                    {
                        return Err(clash(format!(
                            "the note type {:?} ({id}) has fields {:?} and {} templates in the collection, and fields {:?} and {} templates in the package",
                            held.name,
                            names_of(held),
                            held.templates.len(),
                            names_of(incoming),
                            incoming.templates.len()
                        )));
                    }
                    let name = if names.taken(id, &incoming.name) {
                        held.name.clone()
                    } else {
                        incoming.name.clone()
                    };
                    names.set(id, &name);
                    self.notetypes.insert(id, NotetypeFate::Changed(name));
                }
                None => {
                    let mut name = incoming.name.clone();
                    while names.taken(id, &name) {
                        name.push('+');
                    }
                    names.set(id, &name);
                    self.notetypes.insert(id, NotetypeFate::Added(name.clone()));
                    self.plan.notetypes_added.push(DeckImportPlanNotetype {
                        id,
                        package_name_unused: (name != incoming.name).then(|| incoming.name.clone()),
                        name,
                        cards_other: 0,
                    });
                }
            }
        }
        Ok(())
    }

    /// Settles which matched note types differ, comparing raw rows of the base (before any change) and the package; a note type equal to the package's, under the name it would get, is kept.
    fn notetypes_differ(&mut self, base: &Connection, package: &Connection) -> Result<(), Error> {
        let base_content = self.base_content;
        let base_notes_mid: HashMap<i64, i64> = base_content
            .notes
            .iter()
            .map(|note| (note.id, note.mid))
            .collect();
        let package_names: HashMap<i64, &str> = self
            .package
            .content
            .notetypes
            .iter()
            .map(|notetype| (notetype.id, notetype.name.as_str()))
            .collect();
        for (id, fate) in self.notetypes.iter_mut() {
            let NotetypeFate::Changed(name) = fate else {
                continue;
            };
            let held = notetype_raw(base, *id)?;
            let mut incoming = notetype_raw(package, *id)?;
            incoming.name = Value::Text(name.clone());
            if held == incoming {
                *fate = NotetypeFate::Kept;
                continue;
            }
            let cards_other = base_content
                .cards
                .iter()
                .filter(|card| {
                    base_notes_mid.get(&card.nid) == Some(id)
                        && !self.cards_touched.contains(&card.id)
                })
                .count() as u64;
            let package_name = package_names[id];
            self.plan.notetypes_changed.push(DeckImportPlanNotetype {
                id: *id,
                name: name.clone(),
                package_name_unused: (name != package_name).then(|| package_name.to_string()),
                cards_other,
            });
        }
        Ok(())
    }

    /// Writes the merge into `connection`, a copy of the base, from the package's collection `package`, in one transaction.
    fn apply(&mut self, connection: &mut Connection, package: &Connection) -> Result<(), Error> {
        let transaction = connection.transaction()?;
        // Decks.
        for deck in &self.decks_created {
            let mut row = rows_raw(package, "decks", &DECK_COLUMNS, "id = ?1", deck.package_id)?
                .pop()
                .ok_or_else(|| Error::Internal(format!("deck {} has no row", deck.package_id)))?;
            row[0] = Value::Integer(deck.id);
            row[1] = Value::Text(deck.name.clone());
            row_insert(&transaction, "decks", &DECK_COLUMNS, &row)?;
        }
        // Note types.
        for (id, fate) in &self.notetypes {
            let name = match fate {
                NotetypeFate::Kept => continue,
                NotetypeFate::Changed(name) => {
                    transaction.execute("DELETE FROM notetypes WHERE id = ?1", [id])?;
                    transaction.execute("DELETE FROM fields WHERE ntid = ?1", [id])?;
                    transaction.execute("DELETE FROM templates WHERE ntid = ?1", [id])?;
                    name
                }
                NotetypeFate::Added(name) => name,
            };
            let mut row = rows_raw(package, "notetypes", &NOTETYPE_COLUMNS, "id = ?1", *id)?
                .pop()
                .ok_or_else(|| Error::Internal(format!("note type {id} has no row")))?;
            row[1] = Value::Text(name.clone());
            row_insert(&transaction, "notetypes", &NOTETYPE_COLUMNS, &row)?;
            for row in rows_raw(package, "fields", &FIELD_COLUMNS, "ntid = ?1", *id)? {
                row_insert(&transaction, "fields", &FIELD_COLUMNS, &row)?;
            }
            for row in rows_raw(package, "templates", &TEMPLATE_COLUMNS, "ntid = ?1", *id)? {
                row_insert(&transaction, "templates", &TEMPLATE_COLUMNS, &row)?;
            }
        }
        // Notes: a changed one takes the package's row under its own id.
        for (package_id, fate) in &self.notes {
            let id = match fate {
                NoteFate::Kept(_) => continue,
                NoteFate::Changed(id) => {
                    transaction.execute("DELETE FROM notes WHERE id = ?1", [id])?;
                    *id
                }
                NoteFate::Added => *package_id,
            };
            let mut row = rows_raw(package, "notes", &NOTE_COLUMNS, "id = ?1", *package_id)?
                .pop()
                .ok_or_else(|| Error::Internal(format!("note {package_id} has no row")))?;
            row[0] = Value::Integer(id);
            row_insert(&transaction, "notes", &NOTE_COLUMNS, &row)?;
        }
        // Removal before insertion, so that a new card's place counts only the cards that stay.
        for card_id in &self.cards_removed {
            transaction.execute("DELETE FROM cards WHERE id = ?1", [card_id])?;
        }
        for note_id in &self.notes_removed {
            transaction.execute("DELETE FROM notes WHERE id = ?1", [note_id])?;
        }
        // Cards, in package id order, each new.
        let mut new_due: i64 = transaction
            .query_row(
                "SELECT coalesce(max(due), 0) FROM cards WHERE type = ?1",
                [ANKI_CARD_KIND_NEW],
                |row| row.get(0),
            )
            .optional()?
            .unwrap_or(0);
        let package_cards: HashMap<i64, &AnkiCard> = self
            .package
            .content
            .cards
            .iter()
            .map(|card| (card.id, card))
            .collect();
        for card_id in &self.cards_added {
            let card = package_cards[card_id];
            let due = if card.kind == ANKI_CARD_KIND_NEW {
                card.due
            } else {
                new_due.checked_add(1).ok_or_else(|| {
                    clash(format!(
                        "card {card_id} goes after the new cards, and one of them is already due as late as dues go ({new_due})"
                    ))
                })?
            };
            new_due = new_due.max(due);
            let deck_id = self
                .deck_map
                .get(&card.deck_home())
                .ok_or_else(|| Error::Internal(format!("card {card_id}'s deck was not mapped")))?;
            transaction
                .execute(
                    "INSERT INTO cards (id, nid, did, ord, mod, usn, type, queue, due, ivl, factor, reps, lapses, left, odue, odid, flags, data) VALUES (?1, ?2, ?3, ?4, ?5, -1, 0, 0, ?6, 0, 0, 0, 0, 0, 0, 0, 0, '')",
                    params![
                        card.id,
                        self.notes[&card.nid].note_id(card.nid),
                        deck_id,
                        card.ord,
                        card.mod_secs,
                        due
                    ],
                )
                .map_err(merge_sql)?;
        }
        transaction.commit()?;
        Ok(())
    }

    /// Counts the cards outside the package that change between renderable and not.
    fn support_count(&mut self, merged: &AnkiCardsRendered) {
        let before: HashSet<i64> = anki_cards_render(self.base_content)
            .unsupported
            .iter()
            .map(|(id, _)| *id)
            .collect();
        let after: HashSet<i64> = merged.unsupported.iter().map(|(id, _)| *id).collect();
        self.plan.cards_support_changed = self
            .base_content
            .cards
            .iter()
            .filter(|card| !self.cards_touched.contains(&card.id))
            .filter(|card| before.contains(&card.id) != after.contains(&card.id))
            .count() as u64;
    }

    fn finish(self) -> (DeckImportPlan, MergedParts) {
        let mut media = self.previous_media;
        for index in &self.media_added {
            let added = &self.package.media[*index];
            media.insert(
                added.name.clone(),
                MediaManifestEntry {
                    name: added.name.clone(),
                    sha256: added.sha256.clone(),
                    size: added.size,
                },
            );
        }
        (
            self.plan,
            MergedParts {
                media: media.into_values().collect(),
                media_skipped: self.previous_skipped,
                media_added: self.media_added,
                created: self.decks_created.iter().map(|deck| deck.id).collect(),
            },
        )
    }
}
