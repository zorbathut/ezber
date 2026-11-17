//! The index (`index.db`): a cache derived from the snapshots, for fast queries.
//!
//! It is not a persisted format. It can be deleted at any time. When it has applied the start of the imports the log records (in fold order), it applies the rest; it is rebuilt from the snapshots in that order whenever it is missing, unreadable, built by a different `INDEX_VERSION`, or has applied imports that are not the start of the log's. An import updates it with the same step a rebuild repeats per import, so the two agree by construction. Each import's classification as recomputed by that step is kept (`revlog_classifications`), so a rebuild can be checked against the counts the import events recorded (`Store::index_inconsistencies`).
//!
//! Revlog rows are kept for every id ever seen, each in the latest version seen, with the import at which it was first seen, last changed (ignoring `usn`) and last seen. The current revlog is the rows of the latest snapshot; a row last seen earlier has vanished (undone or deleted in Anki), and is current again if it reappears. Cards, notes, decks and note types are those of the latest snapshot.
//!
//! It also caches the efficiency table (`efficiency`), which depends on no import: it is kept across imports and across a rebuild for the imports; a rebuild of an index that is missing, unreadable or of another version leaves it to be built again.
//!
//! Also derived per import: which cards of its snapshot cannot be rendered (and why), how each card's answer stands in its home deck (`anki_render::anki_answer_shares`), and, from its media manifest, which media names stood for which blob, which were missing and which folder entries were skipped; these too are the latest import's. For every card and every deck it has had as its home deck, the import in which it was first seen there and whether Anki had it suspended then.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;

use rusqlite::{Connection, OpenFlags, OptionalExtension, Transaction, params};

use crate::Error;
use crate::anki_read::{
    ANKI_QUEUE_SUSPENDED, AnkiCard, AnkiContent, AnkiDeck, AnkiDeckKind, AnkiField, AnkiNote,
    AnkiNotetype, AnkiNotetypeKind, AnkiRevlog, AnkiTemplate,
};
use crate::anki_render::{AnkiCardsRendered, anki_answer_shares, anki_cards_render};
use crate::anki_snapshot::snapshot_open;
use crate::efficiency::EfficiencyStored;
use crate::error::io_error;
use crate::guessable::GuessableShare;
use crate::media::{
    MediaManifest, MediaManifestEntry, MediaSkipKind, MediaSkipped, media_manifest_read,
};
use crate::store::{StorePaths, file_persist, file_temp, sqlite_busy_timeout_set};

/// Bump whenever the index's tables or what is derived into them change; an index built by another version is rebuilt.
pub const INDEX_VERSION: i64 = 7;

const INDEX_SCHEMA: &str = "
CREATE TABLE index_meta (key TEXT PRIMARY KEY NOT NULL, value ANY NOT NULL) STRICT;
-- The imports applied, in fold order (`event_ledger::events_fold_order`); `position` numbers them from 1.
-- The revlog columns are the classification recomputed when the import was applied, to compare with what its event recorded.
-- `media_manifest_sha256` is NULL for an import made before media was imported.
-- `media_referenced` is NULL when the manifest does not say (format 1) or there is none.
CREATE TABLE index_import (position INTEGER PRIMARY KEY, event_id TEXT NOT NULL UNIQUE, snapshot_sha256 TEXT NOT NULL, media_manifest_sha256 TEXT, media_referenced INTEGER, revlog_new INTEGER NOT NULL, revlog_changed INTEGER NOT NULL, revlog_vanished INTEGER NOT NULL, revlog_reappeared INTEGER NOT NULL) STRICT;
CREATE TABLE revlog (
    id INTEGER PRIMARY KEY, cid INTEGER NOT NULL, usn INTEGER NOT NULL, ease INTEGER NOT NULL, ivl INTEGER NOT NULL, last_ivl INTEGER NOT NULL, factor INTEGER NOT NULL, time INTEGER NOT NULL, kind INTEGER NOT NULL,
    first_seen INTEGER NOT NULL, last_changed INTEGER NOT NULL, last_seen INTEGER NOT NULL
) STRICT;
CREATE INDEX revlog_last_seen ON revlog (last_seen);
CREATE TABLE card (
    id INTEGER PRIMARY KEY, nid INTEGER NOT NULL, did INTEGER NOT NULL, ord INTEGER NOT NULL, mod_secs INTEGER NOT NULL, usn INTEGER NOT NULL, kind INTEGER NOT NULL, queue INTEGER NOT NULL, due INTEGER NOT NULL,
    ivl INTEGER NOT NULL, factor INTEGER NOT NULL, reps INTEGER NOT NULL, lapses INTEGER NOT NULL, left INTEGER NOT NULL, odue INTEGER NOT NULL, odid INTEGER NOT NULL, flags INTEGER NOT NULL, data TEXT NOT NULL
) STRICT;
-- `fields` is a JSON array of strings.
CREATE TABLE note (id INTEGER PRIMARY KEY, guid TEXT NOT NULL, mid INTEGER NOT NULL, mod_secs INTEGER NOT NULL, usn INTEGER NOT NULL, tags TEXT NOT NULL, fields TEXT NOT NULL, csum INTEGER NOT NULL, flags INTEGER NOT NULL, data TEXT NOT NULL) STRICT;
CREATE TABLE deck (id INTEGER PRIMARY KEY, name TEXT NOT NULL, mtime_secs INTEGER NOT NULL, usn INTEGER NOT NULL, kind TEXT NOT NULL) STRICT;
CREATE TABLE notetype (id INTEGER PRIMARY KEY, name TEXT NOT NULL, mtime_secs INTEGER NOT NULL, usn INTEGER NOT NULL, kind TEXT NOT NULL, css TEXT NOT NULL) STRICT;
CREATE TABLE notetype_field (ntid INTEGER NOT NULL, ord INTEGER NOT NULL, name TEXT NOT NULL, PRIMARY KEY (ntid, ord)) STRICT;
CREATE TABLE notetype_template (ntid INTEGER NOT NULL, ord INTEGER NOT NULL, name TEXT NOT NULL, q_format TEXT NOT NULL, a_format TEXT NOT NULL, PRIMARY KEY (ntid, ord)) STRICT;
CREATE TABLE card_unsupported (card_id INTEGER PRIMARY KEY, reason TEXT NOT NULL) STRICT;
CREATE TABLE card_deck_first_seen (card_id INTEGER NOT NULL, deck_id INTEGER NOT NULL, position INTEGER NOT NULL, suspended INTEGER NOT NULL, PRIMARY KEY (card_id, deck_id)) STRICT;
-- Of the latest import's cards with an answer, how it stands in the card's home deck (`guessable::GuessableShare`).
CREATE TABLE card_answer_share (card_id INTEGER PRIMARY KEY, answer_cards INTEGER NOT NULL, deck_answered INTEGER NOT NULL) STRICT;
CREATE TABLE media (name TEXT PRIMARY KEY NOT NULL, sha256 TEXT NOT NULL, size INTEGER NOT NULL) STRICT;
CREATE TABLE media_missing (name TEXT PRIMARY KEY NOT NULL) STRICT;
CREATE TABLE media_skipped (name TEXT PRIMARY KEY NOT NULL, kind TEXT NOT NULL) STRICT;
-- The latest efficiency table built (`efficiency::EfficiencyStored`), at most one.
CREATE TABLE efficiency_table (id INTEGER PRIMARY KEY CHECK (id = 1), key TEXT NOT NULL, entries TEXT NOT NULL) STRICT;
";

/// One import as the index knows it: the import event and the files it names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexImport {
    pub event_id: String,
    pub snapshot_sha256: String,
    /// None for an import made before media was imported.
    pub media_manifest_sha256: Option<String>,
}

/// What an import adds to the index beyond its snapshot's rows, derived from the snapshot and the media manifest. `IndexDerived::new` is the one way to make it, for an import and a rebuild alike.
pub(crate) struct IndexDerived {
    unsupported: Vec<(i64, String)>,
    manifest: Option<MediaManifest>,
}

impl IndexDerived {
    pub(crate) fn new(
        rendered: &AnkiCardsRendered,
        manifest: Option<MediaManifest>,
    ) -> IndexDerived {
        IndexDerived {
            unsupported: rendered
                .unsupported
                .iter()
                .map(|(card_id, reason)| (*card_id, reason.to_string()))
                .collect(),
            manifest,
        }
    }

    fn rebuilt(
        paths: &StorePaths,
        import: &IndexImport,
        content: &AnkiContent,
    ) -> Result<IndexDerived, Error> {
        let manifest = match &import.media_manifest_sha256 {
            Some(sha256) => Some(media_manifest_read(paths, sha256)?),
            None => None,
        };
        Ok(IndexDerived::new(&anki_cards_render(content), manifest))
    }
}

/// The latest import's media, as its manifest records it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexMedia {
    pub manifest_sha256: String,
    /// Names with a stored blob.
    pub present: u64,
    pub present_bytes: u64,
    /// Names the renderable cards referenced; None when the manifest does not say (format 1).
    pub referenced: Option<u64>,
    /// Referenced names with no file, sorted.
    pub missing: Vec<String>,
    /// Folder entries not stored, by name.
    pub skipped: Vec<MediaSkipped>,
}

/// Why the index was rebuilt when the store was opened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IndexRebuildReason {
    Missing,
    Unreadable {
        detail: String,
    },
    Version {
        found: i64,
        expected: i64,
    },
    /// It had not applied exactly the imports the event log records.
    Imports,
}

impl fmt::Display for IndexRebuildReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            IndexRebuildReason::Missing => write!(f, "there was no index"),
            IndexRebuildReason::Unreadable { detail } => {
                write!(f, "the index was unreadable ({detail})")
            }
            IndexRebuildReason::Version { found, expected } => write!(
                f,
                "the index was built by index version {found}, this program uses {expected}"
            ),
            IndexRebuildReason::Imports => {
                write!(f, "the index did not match the imports in the event log")
            }
        }
    }
}

/// How the rows of a new snapshot compare with every earlier one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RevlogClassification {
    pub new: u64,
    /// Seen before, and differing from the last version seen in a column other than `usn`.
    pub changed: u64,
    /// In the previous snapshot, absent from this one.
    pub vanished: u64,
    /// Absent from the previous snapshot, seen in an earlier one, present in this one; may also be counted as changed.
    pub reappeared: u64,
}

/// When the index first saw a card in a deck (as its home deck).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardDeckFirstSeen {
    pub card_id: i64,
    pub deck_id: i64,
    pub import_event_id: String,
    /// Whether Anki had it suspended in that import's snapshot.
    pub suspended: bool,
}

/// A revlog row absent from the latest snapshot, with the import it was last seen in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RevlogVanished {
    pub row: AnkiRevlog,
    pub last_seen_event_id: String,
    pub last_seen_snapshot_sha256: String,
}

/// Where in the import history a revlog row was first seen, last changed and last seen, by import event id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RevlogHistory {
    pub id: i64,
    pub first_seen_event_id: String,
    pub last_changed_event_id: String,
    pub last_seen_event_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexCounts {
    pub cards: u64,
    pub notes: u64,
    pub decks: u64,
    pub notetypes: u64,
    pub revlog_current: u64,
    pub revlog_vanished: u64,
}

/// A revlog row as stored in the index, with its history positions.
struct RevlogKnown {
    row: AnkiRevlog,
    last_changed: i64,
    last_seen: i64,
}

fn deck_kind_text(kind: AnkiDeckKind) -> &'static str {
    match kind {
        AnkiDeckKind::Normal => "normal",
        AnkiDeckKind::Filtered => "filtered",
    }
}

fn deck_kind_parse(text: &str) -> Result<AnkiDeckKind, Error> {
    match text {
        "normal" => Ok(AnkiDeckKind::Normal),
        "filtered" => Ok(AnkiDeckKind::Filtered),
        other => Err(Error::Internal(format!(
            "index holds unknown deck kind {other:?}"
        ))),
    }
}

fn notetype_kind_text(kind: AnkiNotetypeKind) -> &'static str {
    match kind {
        AnkiNotetypeKind::Normal => "normal",
        AnkiNotetypeKind::Cloze => "cloze",
    }
}

fn notetype_kind_parse(text: &str) -> Result<AnkiNotetypeKind, Error> {
    match text {
        "normal" => Ok(AnkiNotetypeKind::Normal),
        "cloze" => Ok(AnkiNotetypeKind::Cloze),
        other => Err(Error::Internal(format!(
            "index holds unknown note type kind {other:?}"
        ))),
    }
}

fn count(connection: &Connection, sql: &str) -> Result<u64, Error> {
    let value: i64 = connection.query_row(sql, [], |row| row.get(0))?;
    Ok(value as u64)
}

pub struct AnkiIndex {
    connection: Connection,
}

impl AnkiIndex {
    /// Opens the index for the imports `imports` (in fold order). One rule covers an import made here, one that arrived from another store and an index left behind by a crash: an index that applied the start of `imports` applies the rest; any other is rebuilt from the snapshots, keeping its efficiency table, which depends on no import. Returns why it was rebuilt, if it was.
    pub(crate) fn open(
        paths: &StorePaths,
        imports: &[IndexImport],
    ) -> Result<(AnkiIndex, Option<IndexRebuildReason>), Error> {
        let (reason, efficiency) = match AnkiIndex::open_existing(paths)? {
            Err(reason) => (reason, None),
            Ok(mut index) => {
                let version: Option<i64> = index
                    .connection
                    .query_row(
                        "SELECT value FROM index_meta WHERE key = 'index_version'",
                        [],
                        |row| row.get(0),
                    )
                    .optional()?;
                match version {
                    None => (
                        IndexRebuildReason::Unreadable {
                            detail: "it records no index version".to_string(),
                        },
                        None,
                    ),
                    Some(found) if found != INDEX_VERSION => (
                        IndexRebuildReason::Version {
                            found,
                            expected: INDEX_VERSION,
                        },
                        None,
                    ),
                    Some(_) => match index.table_missing()? {
                        Some(table) => (
                            IndexRebuildReason::Unreadable {
                                detail: format!("it has no {table} table"),
                            },
                            None,
                        ),
                        None => {
                            let applied = index.imports()?;
                            if let Some(remaining) = imports.strip_prefix(applied.as_slice()) {
                                for import in remaining {
                                    index.apply_rebuilt(paths, import)?;
                                }
                                return Ok((index, None));
                            }
                            (IndexRebuildReason::Imports, index.efficiency_table_read()?)
                        }
                    },
                }
            }
        };
        let index = AnkiIndex::rebuild(paths, imports)?;
        if let Some(efficiency) = efficiency {
            index.efficiency_table_write(&efficiency)?;
        }
        Ok((index, Some(reason)))
    }

    fn open_existing(paths: &StorePaths) -> Result<Result<AnkiIndex, IndexRebuildReason>, Error> {
        if !paths.index.try_exists().map_err(io_error(&paths.index))? {
            return Ok(Err(IndexRebuildReason::Missing));
        }
        let connection = AnkiIndex::connection_open(&paths.index)?;
        // A file that is not a database, or lacks our metadata table, is a cache to throw away, not an error.
        let has_meta = connection.query_row(
            "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = 'index_meta'",
            [],
            |row| row.get::<_, i64>(0),
        );
        match has_meta {
            Ok(1) => Ok(Ok(AnkiIndex { connection })),
            Ok(_) => Ok(Err(IndexRebuildReason::Unreadable {
                detail: "it has no index_meta table".to_string(),
            })),
            Err(error) if error.sqlite_error_code() == Some(rusqlite::ErrorCode::NotADatabase) => {
                Ok(Err(IndexRebuildReason::Unreadable {
                    detail: error.to_string(),
                }))
            }
            Err(error) => Err(error.into()),
        }
    }

    /// The first table `INDEX_SCHEMA` creates that the index lacks, if any: an index recording this version can still lack one, as a development build of the version can leave it.
    fn table_missing(&self) -> Result<Option<&'static str>, Error> {
        for table in INDEX_SCHEMA.lines().filter_map(|line| {
            line.strip_prefix("CREATE TABLE ")?
                .split_whitespace()
                .next()
        }) {
            let found: i64 = self.connection.query_row(
                "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
                [table],
                |row| row.get(0),
            )?;
            if found == 0 {
                return Ok(Some(table));
            }
        }
        Ok(None)
    }

    fn connection_open(path: &std::path::Path) -> Result<Connection, Error> {
        let connection = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        sqlite_busy_timeout_set(&connection)?;
        Ok(connection)
    }

    /// Builds a fresh index in a temporary file, applying every import in order, and moves it into place. A failure (such as a missing snapshot) leaves any existing index file as it was. The efficiency table is left to the caller.
    fn rebuild(paths: &StorePaths, imports: &[IndexImport]) -> Result<AnkiIndex, Error> {
        let temp = file_temp(paths, "index-", ".db")?.into_temp_path();
        {
            let connection = Connection::open(&temp)?;
            connection.execute_batch(INDEX_SCHEMA)?;
            connection.execute(
                "INSERT INTO index_meta (key, value) VALUES ('index_version', ?1)",
                [INDEX_VERSION],
            )?;
            let mut index = AnkiIndex { connection };
            for import in imports {
                index.apply_rebuilt(paths, import)?;
            }
            index.connection.close().map_err(|(_, error)| error)?;
        }
        file_persist(temp, &paths.index, true)?;
        Ok(AnkiIndex {
            connection: AnkiIndex::connection_open(&paths.index)?,
        })
    }

    /// Applies an import recorded in the log from its stored snapshot and manifest, as a rebuild does.
    fn apply_rebuilt(&mut self, paths: &StorePaths, import: &IndexImport) -> Result<(), Error> {
        let snapshot = snapshot_open(paths, &import.snapshot_sha256)?;
        let content = snapshot.collection().content()?;
        let derived = IndexDerived::rebuilt(paths, import, &content)?;
        self.apply(import, &content, &derived, |_| Ok(()))
    }

    fn position_latest(connection: &Connection) -> Result<i64, Error> {
        Ok(connection.query_row(
            "SELECT coalesce(max(position), 0) FROM index_import",
            [],
            |row| row.get(0),
        )?)
    }

    fn revlog_known(connection: &Connection) -> Result<HashMap<i64, RevlogKnown>, Error> {
        let mut statement = connection.prepare("SELECT id, cid, usn, ease, ivl, last_ivl, factor, time, kind, last_changed, last_seen FROM revlog")?;
        let rows = statement.query_map([], |row| {
            Ok(RevlogKnown {
                row: AnkiRevlog {
                    id: row.get(0)?,
                    cid: row.get(1)?,
                    usn: row.get(2)?,
                    ease: row.get(3)?,
                    ivl: row.get(4)?,
                    last_ivl: row.get(5)?,
                    factor: row.get(6)?,
                    time: row.get(7)?,
                    kind: row.get(8)?,
                },
                last_changed: row.get(9)?,
                last_seen: row.get(10)?,
            })
        })?;
        let mut known = HashMap::new();
        for row in rows {
            let row = row?;
            known.insert(row.row.id, row);
        }
        Ok(known)
    }

    fn classify(
        known: &HashMap<i64, RevlogKnown>,
        latest: i64,
        rows: &[AnkiRevlog],
    ) -> RevlogClassification {
        let mut classification = RevlogClassification::default();
        for row in rows {
            match known.get(&row.id) {
                None => classification.new += 1,
                Some(previous) => {
                    if !previous.row.same_ignoring_usn(row) {
                        classification.changed += 1;
                    }
                    if previous.last_seen < latest {
                        classification.reappeared += 1;
                    }
                }
            }
        }
        if latest > 0 {
            let present: HashSet<i64> = rows.iter().map(|row| row.id).collect();
            classification.vanished = known
                .values()
                .filter(|previous| {
                    previous.last_seen == latest && !present.contains(&previous.row.id)
                })
                .count() as u64;
        }
        classification
    }

    /// Applies one import's snapshot content as the newest import, all in one transaction. `record` is called with the classification before the transaction commits, and the transaction commits only if it succeeds; an import uses it to append its event, so the event's counts are exactly those the index applied.
    pub(crate) fn apply<T>(
        &mut self,
        import: &IndexImport,
        content: &AnkiContent,
        derived: &IndexDerived,
        record: impl FnOnce(RevlogClassification) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let transaction = self.connection.transaction()?;
        let known = AnkiIndex::revlog_known(&transaction)?;
        let latest = AnkiIndex::position_latest(&transaction)?;
        let classification = AnkiIndex::classify(&known, latest, &content.revlog);
        let position = latest + 1;
        transaction.execute(
            "INSERT INTO index_import (position, event_id, snapshot_sha256, media_manifest_sha256, media_referenced, revlog_new, revlog_changed, revlog_vanished, revlog_reappeared) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![position, import.event_id, import.snapshot_sha256, import.media_manifest_sha256, derived.manifest.as_ref().and_then(|manifest| manifest.referenced.as_ref()).map(|names| names.len() as i64), classification.new as i64, classification.changed as i64, classification.vanished as i64, classification.reappeared as i64],
        )?;
        {
            let mut insert = transaction.prepare(
                "INSERT OR REPLACE INTO revlog (id, cid, usn, ease, ivl, last_ivl, factor, time, kind, first_seen, last_changed, last_seen) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, coalesce((SELECT first_seen FROM revlog WHERE id = ?1), ?10), ?11, ?10)",
            )?;
            for row in &content.revlog {
                let last_changed = match known.get(&row.id) {
                    Some(previous) if previous.row.same_ignoring_usn(row) => previous.last_changed,
                    _ => position,
                };
                insert.execute(params![
                    row.id,
                    row.cid,
                    row.usn,
                    row.ease,
                    row.ivl,
                    row.last_ivl,
                    row.factor,
                    row.time,
                    row.kind,
                    position,
                    last_changed
                ])?;
            }
        }
        AnkiIndex::latest_replace(&transaction, content)?;
        AnkiIndex::derived_replace(&transaction, position, content, derived)?;
        let recorded = record(classification)?;
        transaction.commit()?;
        Ok(recorded)
    }

    fn latest_replace(transaction: &Transaction, content: &AnkiContent) -> Result<(), Error> {
        transaction.execute_batch("DELETE FROM card; DELETE FROM note; DELETE FROM deck; DELETE FROM notetype; DELETE FROM notetype_field; DELETE FROM notetype_template;")?;
        let mut insert = transaction.prepare("INSERT INTO card (id, nid, did, ord, mod_secs, usn, kind, queue, due, ivl, factor, reps, lapses, left, odue, odid, flags, data) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)")?;
        for card in &content.cards {
            insert.execute(params![
                card.id,
                card.nid,
                card.did,
                card.ord,
                card.mod_secs,
                card.usn,
                card.kind,
                card.queue,
                card.due,
                card.ivl,
                card.factor,
                card.reps,
                card.lapses,
                card.left,
                card.odue,
                card.odid,
                card.flags,
                card.data
            ])?;
        }
        let mut insert = transaction.prepare("INSERT INTO note (id, guid, mid, mod_secs, usn, tags, fields, csum, flags, data) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)")?;
        for note in &content.notes {
            insert.execute(params![
                note.id,
                note.guid,
                note.mid,
                note.mod_secs,
                note.usn,
                note.tags,
                serde_json::to_string(&note.fields)?,
                note.csum,
                note.flags,
                note.data
            ])?;
        }
        let mut insert = transaction.prepare(
            "INSERT INTO deck (id, name, mtime_secs, usn, kind) VALUES (?1, ?2, ?3, ?4, ?5)",
        )?;
        for deck in &content.decks {
            insert.execute(params![
                deck.id,
                deck.name,
                deck.mtime_secs,
                deck.usn,
                deck_kind_text(deck.kind)
            ])?;
        }
        let mut insert = transaction.prepare("INSERT INTO notetype (id, name, mtime_secs, usn, kind, css) VALUES (?1, ?2, ?3, ?4, ?5, ?6)")?;
        let mut insert_field = transaction
            .prepare("INSERT INTO notetype_field (ntid, ord, name) VALUES (?1, ?2, ?3)")?;
        let mut insert_template = transaction.prepare("INSERT INTO notetype_template (ntid, ord, name, q_format, a_format) VALUES (?1, ?2, ?3, ?4, ?5)")?;
        for notetype in &content.notetypes {
            insert.execute(params![
                notetype.id,
                notetype.name,
                notetype.mtime_secs,
                notetype.usn,
                notetype_kind_text(notetype.kind),
                notetype.css
            ])?;
            for field in &notetype.fields {
                insert_field.execute(params![notetype.id, field.ord, field.name])?;
            }
            for template in &notetype.templates {
                insert_template.execute(params![
                    notetype.id,
                    template.ord,
                    template.name,
                    template.q_format,
                    template.a_format
                ])?;
            }
        }
        Ok(())
    }

    fn derived_replace(
        transaction: &Transaction,
        position: i64,
        content: &AnkiContent,
        derived: &IndexDerived,
    ) -> Result<(), Error> {
        transaction.execute_batch(
            "DELETE FROM card_unsupported; DELETE FROM card_answer_share; DELETE FROM media; DELETE FROM media_missing; DELETE FROM media_skipped;",
        )?;
        let mut insert = transaction.prepare("INSERT INTO card_answer_share (card_id, answer_cards, deck_answered) VALUES (?1, ?2, ?3)")?;
        for (card_id, share) in anki_answer_shares(content) {
            insert.execute(params![
                card_id,
                share.answer_cards as i64,
                share.deck_answered as i64
            ])?;
        }
        let mut insert = transaction
            .prepare("INSERT INTO card_unsupported (card_id, reason) VALUES (?1, ?2)")?;
        for (card_id, reason) in &derived.unsupported {
            insert.execute(params![card_id, reason])?;
        }
        let mut insert = transaction.prepare("INSERT OR IGNORE INTO card_deck_first_seen (card_id, deck_id, position, suspended) VALUES (?1, ?2, ?3, ?4)")?;
        for card in &content.cards {
            insert.execute(params![
                card.id,
                card.deck_home(),
                position,
                card.queue == ANKI_QUEUE_SUSPENDED
            ])?;
        }
        if let Some(manifest) = &derived.manifest {
            let mut insert = transaction
                .prepare("INSERT INTO media (name, sha256, size) VALUES (?1, ?2, ?3)")?;
            for entry in &manifest.media {
                insert.execute(params![entry.name, entry.sha256, entry.size as i64])?;
            }
            let mut insert = transaction.prepare("INSERT INTO media_missing (name) VALUES (?1)")?;
            for name in &manifest.missing {
                insert.execute([name])?;
            }
            let mut insert =
                transaction.prepare("INSERT INTO media_skipped (name, kind) VALUES (?1, ?2)")?;
            for skipped in &manifest.skipped {
                insert.execute(params![skipped.name, serde_json::to_string(&skipped.kind)?])?;
            }
        }
        Ok(())
    }

    /// The imports applied, in fold order.
    pub fn imports(&self) -> Result<Vec<IndexImport>, Error> {
        let mut statement = self.connection.prepare(
            "SELECT event_id, snapshot_sha256, media_manifest_sha256 FROM index_import ORDER BY position",
        )?;
        let imports = statement
            .query_map([], |row| {
                Ok(IndexImport {
                    event_id: row.get(0)?,
                    snapshot_sha256: row.get(1)?,
                    media_manifest_sha256: row.get(2)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(imports)
    }

    /// The efficiency table stored, if one is.
    pub fn efficiency_table_read(&self) -> Result<Option<EfficiencyStored>, Error> {
        Ok(self
            .connection
            .query_row(
                "SELECT key, entries FROM efficiency_table WHERE id = 1",
                [],
                |row| {
                    Ok(EfficiencyStored {
                        key: row.get(0)?,
                        entries: row.get(1)?,
                    })
                },
            )
            .optional()?)
    }

    /// Stores an efficiency table in place of any there was.
    pub fn efficiency_table_write(&self, stored: &EfficiencyStored) -> Result<(), Error> {
        self.connection.execute(
            "INSERT OR REPLACE INTO efficiency_table (id, key, entries) VALUES (1, ?1, ?2)",
            params![stored.key, stored.entries],
        )?;
        Ok(())
    }

    /// The latest import applied, if any.
    pub fn import_latest(&self) -> Result<Option<IndexImport>, Error> {
        Ok(self.imports()?.pop())
    }

    /// How the answer of each card of the latest snapshot that has one stands in its home deck, by card id.
    pub fn card_answer_shares(&self) -> Result<BTreeMap<i64, GuessableShare>, Error> {
        let mut statement = self
            .connection
            .prepare("SELECT card_id, answer_cards, deck_answered FROM card_answer_share")?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                GuessableShare {
                    answer_cards: row.get::<_, i64>(1)? as u64,
                    deck_answered: row.get::<_, i64>(2)? as u64,
                },
            ))
        })?;
        Ok(rows.collect::<rusqlite::Result<BTreeMap<_, _>>>()?)
    }

    /// Cards of the latest snapshot that cannot be rendered, by id, with why.
    pub fn cards_unsupported(&self) -> Result<Vec<(i64, String)>, Error> {
        let mut statement = self
            .connection
            .prepare("SELECT card_id, reason FROM card_unsupported ORDER BY card_id")?;
        let rows = statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// For every card and each deck it has had as its home deck, by card and deck id: the import in which it was first seen there (by event id) and whether Anki had it suspended then.
    pub fn cards_deck_first_seen(&self) -> Result<Vec<CardDeckFirstSeen>, Error> {
        let mut statement = self.connection.prepare("SELECT f.card_id, f.deck_id, i.event_id, f.suspended FROM card_deck_first_seen f JOIN index_import i ON i.position = f.position ORDER BY f.card_id, f.deck_id")?;
        let rows = statement
            .query_map([], |row| {
                Ok(CardDeckFirstSeen {
                    card_id: row.get(0)?,
                    deck_id: row.get(1)?,
                    import_event_id: row.get(2)?,
                    suspended: row.get(3)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// The latest import's media; None when that import recorded none (it was made before media was imported) or there is no import.
    pub fn media(&self) -> Result<Option<IndexMedia>, Error> {
        let Some(IndexImport {
            media_manifest_sha256: Some(manifest_sha256),
            ..
        }) = self.import_latest()?
        else {
            return Ok(None);
        };
        let referenced: Option<i64> = self.connection.query_row(
            "SELECT media_referenced FROM index_import ORDER BY position DESC LIMIT 1",
            [],
            |row| row.get(0),
        )?;
        let (present, present_bytes): (i64, i64) = self.connection.query_row(
            "SELECT count(*), coalesce(sum(size), 0) FROM media",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        let mut statement = self
            .connection
            .prepare("SELECT name FROM media_missing ORDER BY name")?;
        let missing = statement
            .query_map([], |row| row.get(0))?
            .collect::<rusqlite::Result<Vec<String>>>()?;
        let mut statement = self
            .connection
            .prepare("SELECT name, kind FROM media_skipped ORDER BY name")?;
        let skipped_rows = statement
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let skipped = skipped_rows
            .into_iter()
            .map(|(name, kind)| {
                Ok(MediaSkipped {
                    name,
                    kind: serde_json::from_str::<MediaSkipKind>(&kind)?,
                })
            })
            .collect::<Result<Vec<_>, Error>>()?;
        Ok(Some(IndexMedia {
            manifest_sha256,
            present: present as u64,
            present_bytes: present_bytes as u64,
            referenced: referenced.map(|count| count as u64),
            missing,
            skipped,
        }))
    }

    /// Every media file of the latest import's manifest, by name.
    pub fn media_entries(&self) -> Result<Vec<MediaManifestEntry>, Error> {
        let mut statement = self
            .connection
            .prepare("SELECT name, sha256, size FROM media ORDER BY name")?;
        let rows = statement
            .query_map([], |row| {
                Ok(MediaManifestEntry {
                    name: row.get(0)?,
                    sha256: row.get(1)?,
                    size: row.get::<_, i64>(2)? as u64,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// The blob a media name stands for in the latest import's manifest; None for a name it does not hold (missing, unreferenced, or no manifest).
    pub fn media_lookup(&self, name: &str) -> Result<Option<MediaManifestEntry>, Error> {
        Ok(self
            .connection
            .query_row(
                "SELECT name, sha256, size FROM media WHERE name = ?1",
                [name],
                |row| {
                    Ok(MediaManifestEntry {
                        name: row.get(0)?,
                        sha256: row.get(1)?,
                        size: row.get::<_, i64>(2)? as u64,
                    })
                },
            )
            .optional()?)
    }

    /// One card of the latest snapshot.
    pub fn card(&self, id: i64) -> Result<Option<AnkiCard>, Error> {
        Ok(self.cards_where("WHERE id = ?1", [id])?.pop())
    }

    /// One note of the latest snapshot.
    pub fn note(&self, id: i64) -> Result<Option<AnkiNote>, Error> {
        Ok(self.notes_where("WHERE id = ?1", [id])?.pop())
    }

    /// One note type of the latest snapshot, with its fields and templates.
    pub fn notetype(&self, id: i64) -> Result<Option<AnkiNotetype>, Error> {
        Ok(self.notetypes_where("WHERE id = ?1", [id])?.pop())
    }

    /// Cards of the latest snapshot, by id.
    pub fn cards(&self) -> Result<Vec<AnkiCard>, Error> {
        self.cards_where("", [])
    }

    fn cards_where<P: rusqlite::Params>(
        &self,
        filter: &str,
        params: P,
    ) -> Result<Vec<AnkiCard>, Error> {
        let mut statement = self.connection.prepare(&format!("SELECT id, nid, did, ord, mod_secs, usn, kind, queue, due, ivl, factor, reps, lapses, left, odue, odid, flags, data FROM card {filter} ORDER BY id"))?;
        let cards = statement
            .query_map(params, |row| {
                Ok(AnkiCard {
                    id: row.get(0)?,
                    nid: row.get(1)?,
                    did: row.get(2)?,
                    ord: row.get(3)?,
                    mod_secs: row.get(4)?,
                    usn: row.get(5)?,
                    kind: row.get(6)?,
                    queue: row.get(7)?,
                    due: row.get(8)?,
                    ivl: row.get(9)?,
                    factor: row.get(10)?,
                    reps: row.get(11)?,
                    lapses: row.get(12)?,
                    left: row.get(13)?,
                    odue: row.get(14)?,
                    odid: row.get(15)?,
                    flags: row.get(16)?,
                    data: row.get(17)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(cards)
    }

    /// Notes of the latest snapshot, by id.
    pub fn notes(&self) -> Result<Vec<AnkiNote>, Error> {
        self.notes_where("", [])
    }

    fn notes_where<P: rusqlite::Params>(
        &self,
        filter: &str,
        params: P,
    ) -> Result<Vec<AnkiNote>, Error> {
        let mut statement = self.connection.prepare(&format!("SELECT id, guid, mid, mod_secs, usn, tags, fields, csum, flags, data FROM note {filter} ORDER BY id"))?;
        let rows = statement
            .query_map(params, |row| {
                Ok((
                    AnkiNote {
                        id: row.get(0)?,
                        guid: row.get(1)?,
                        mid: row.get(2)?,
                        mod_secs: row.get(3)?,
                        usn: row.get(4)?,
                        tags: row.get(5)?,
                        fields: Vec::new(),
                        csum: row.get(7)?,
                        flags: row.get(8)?,
                        data: row.get(9)?,
                    },
                    row.get::<_, String>(6)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        rows.into_iter()
            .map(|(mut note, fields)| {
                note.fields = serde_json::from_str(&fields)?;
                Ok(note)
            })
            .collect()
    }

    /// Decks of the latest snapshot, by id.
    pub fn decks(&self) -> Result<Vec<AnkiDeck>, Error> {
        let mut statement = self
            .connection
            .prepare("SELECT id, name, mtime_secs, usn, kind FROM deck ORDER BY id")?;
        let rows = statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, String>(4)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        rows.into_iter()
            .map(|(id, name, mtime_secs, usn, kind)| {
                Ok(AnkiDeck {
                    id,
                    name,
                    mtime_secs,
                    usn,
                    kind: deck_kind_parse(&kind)?,
                })
            })
            .collect()
    }

    /// Note types of the latest snapshot, by id, with fields and templates in `ord` order.
    pub fn notetypes(&self) -> Result<Vec<AnkiNotetype>, Error> {
        self.notetypes_where("", [])
    }

    fn notetypes_where<P: rusqlite::Params>(
        &self,
        filter: &str,
        params: P,
    ) -> Result<Vec<AnkiNotetype>, Error> {
        let mut statement = self.connection.prepare(&format!(
            "SELECT id, name, mtime_secs, usn, kind, css FROM notetype {filter} ORDER BY id"
        ))?;
        let rows = statement
            .query_map(params, |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut fields = self
            .connection
            .prepare("SELECT ord, name FROM notetype_field WHERE ntid = ?1 ORDER BY ord")?;
        let mut templates = self.connection.prepare("SELECT ord, name, q_format, a_format FROM notetype_template WHERE ntid = ?1 ORDER BY ord")?;
        let mut notetypes = Vec::with_capacity(rows.len());
        for (id, name, mtime_secs, usn, kind, css) in rows {
            notetypes.push(AnkiNotetype {
                id,
                name,
                mtime_secs,
                usn,
                kind: notetype_kind_parse(&kind)?,
                css,
                fields: fields
                    .query_map([id], |row| {
                        Ok(AnkiField {
                            ord: row.get(0)?,
                            name: row.get(1)?,
                        })
                    })?
                    .collect::<rusqlite::Result<Vec<_>>>()?,
                templates: templates
                    .query_map([id], |row| {
                        Ok(AnkiTemplate {
                            ord: row.get(0)?,
                            name: row.get(1)?,
                            q_format: row.get(2)?,
                            a_format: row.get(3)?,
                        })
                    })?
                    .collect::<rusqlite::Result<Vec<_>>>()?,
            });
        }
        Ok(notetypes)
    }

    /// The revlog of the latest snapshot, by id.
    pub fn revlog_current(&self) -> Result<Vec<AnkiRevlog>, Error> {
        let mut statement = self.connection.prepare("SELECT id, cid, usn, ease, ivl, last_ivl, factor, time, kind FROM revlog WHERE last_seen = (SELECT max(position) FROM index_import) ORDER BY id")?;
        let rows = statement
            .query_map([], |row| {
                Ok(AnkiRevlog {
                    id: row.get(0)?,
                    cid: row.get(1)?,
                    usn: row.get(2)?,
                    ease: row.get(3)?,
                    ivl: row.get(4)?,
                    last_ivl: row.get(5)?,
                    factor: row.get(6)?,
                    time: row.get(7)?,
                    kind: row.get(8)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Revlog rows seen in an earlier snapshot and absent from the latest, by id, each in the last version seen.
    pub fn revlog_vanished(&self) -> Result<Vec<RevlogVanished>, Error> {
        let mut statement = self.connection.prepare(
            "SELECT r.id, r.cid, r.usn, r.ease, r.ivl, r.last_ivl, r.factor, r.time, r.kind, i.event_id, i.snapshot_sha256 FROM revlog r JOIN index_import i ON i.position = r.last_seen WHERE r.last_seen < (SELECT max(position) FROM index_import) ORDER BY r.id",
        )?;
        let rows = statement
            .query_map([], |row| {
                Ok(RevlogVanished {
                    row: AnkiRevlog {
                        id: row.get(0)?,
                        cid: row.get(1)?,
                        usn: row.get(2)?,
                        ease: row.get(3)?,
                        ivl: row.get(4)?,
                        last_ivl: row.get(5)?,
                        factor: row.get(6)?,
                        time: row.get(7)?,
                        kind: row.get(8)?,
                    },
                    last_seen_event_id: row.get(9)?,
                    last_seen_snapshot_sha256: row.get(10)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// For every revlog row ever seen, by id, the imports at which it was first seen, last changed and last seen.
    pub fn revlog_history(&self) -> Result<Vec<RevlogHistory>, Error> {
        let mut statement = self.connection.prepare(
            "SELECT r.id, f.event_id, c.event_id, s.event_id FROM revlog r JOIN index_import f ON f.position = r.first_seen JOIN index_import c ON c.position = r.last_changed JOIN index_import s ON s.position = r.last_seen ORDER BY r.id",
        )?;
        let rows = statement
            .query_map([], |row| {
                Ok(RevlogHistory {
                    id: row.get(0)?,
                    first_seen_event_id: row.get(1)?,
                    last_changed_event_id: row.get(2)?,
                    last_seen_event_id: row.get(3)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// For each import applied, in fold order, its event id and the classification recomputed from the snapshots.
    pub fn revlog_classifications(&self) -> Result<Vec<(String, RevlogClassification)>, Error> {
        let mut statement = self.connection.prepare("SELECT event_id, revlog_new, revlog_changed, revlog_vanished, revlog_reappeared FROM index_import ORDER BY position")?;
        let rows = statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    RevlogClassification {
                        new: row.get::<_, i64>(1)? as u64,
                        changed: row.get::<_, i64>(2)? as u64,
                        vanished: row.get::<_, i64>(3)? as u64,
                        reappeared: row.get::<_, i64>(4)? as u64,
                    },
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn counts(&self) -> Result<IndexCounts, Error> {
        let connection = &self.connection;
        Ok(IndexCounts {
            cards: count(connection, "SELECT count(*) FROM card")?,
            notes: count(connection, "SELECT count(*) FROM note")?,
            decks: count(connection, "SELECT count(*) FROM deck")?,
            notetypes: count(connection, "SELECT count(*) FROM notetype")?,
            revlog_current: count(
                connection,
                "SELECT count(*) FROM revlog WHERE last_seen = (SELECT max(position) FROM index_import)",
            )?,
            revlog_vanished: count(
                connection,
                "SELECT count(*) FROM revlog WHERE last_seen < (SELECT max(position) FROM index_import)",
            )?,
        })
    }
}
