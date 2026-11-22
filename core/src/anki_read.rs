//! Reading a standalone copy of an Anki collection (schema 18) into plain structs.
//!
//! Every cell is type-checked: Anki's tables declare loose column types, and real collections hold, for instance, REAL values in integer columns (Anki's own `fix_props.sql` repairs them). Such a cell is refused with the table, row and column named, never converted.
//!
//! Only what Ezber uses is read; the collection itself is preserved whole in the snapshot store, so nothing else needs carrying. Rows come back in id order (note-type fields and templates in `ord` order), never in whatever order SQLite happens to return.

use std::cmp::Ordering;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use prost::Message;
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags, Row};

use crate::{Error, ErrorUser};

/// A `revlog` row, every column verbatim.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnkiRevlog {
    /// The review time in Unix milliseconds, and the row's identity.
    pub id: i64,
    pub cid: i64,
    pub usn: i64,
    pub ease: i64,
    pub ivl: i64,
    /// Column `lastIvl`.
    pub last_ivl: i64,
    pub factor: i64,
    pub time: i64,
    /// Column `type`.
    pub kind: i64,
}

impl AnkiRevlog {
    /// Whether two versions of a row agree in everything but `usn`, which Anki's sync rewrites.
    pub fn same_ignoring_usn(&self, other: &AnkiRevlog) -> bool {
        // Destructured so that a column added to the struct must be considered here.
        let AnkiRevlog {
            id,
            cid,
            usn: _,
            ease,
            ivl,
            last_ivl,
            factor,
            time,
            kind,
        } = self;
        (*id, *cid, *ease, *ivl, *last_ivl, *factor, *time, *kind)
            == (
                other.id,
                other.cid,
                other.ease,
                other.ivl,
                other.last_ivl,
                other.factor,
                other.time,
                other.kind,
            )
    }
}

/// Anki's `cards.queue` for a suspended card.
pub const ANKI_QUEUE_SUSPENDED: i64 = -1;

/// Anki's `cards.type` for a new card, whose `due` is then its position in the new-card queue.
pub const ANKI_CARD_KIND_NEW: i64 = 0;

/// A `cards` row, every column verbatim.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnkiCard {
    pub id: i64,
    pub nid: i64,
    pub did: i64,
    pub ord: i64,
    /// Column `mod`, in seconds.
    pub mod_secs: i64,
    pub usn: i64,
    /// Column `type`.
    pub kind: i64,
    pub queue: i64,
    pub due: i64,
    pub ivl: i64,
    pub factor: i64,
    pub reps: i64,
    pub lapses: i64,
    pub left: i64,
    pub odue: i64,
    pub odid: i64,
    pub flags: i64,
    /// JSON text holding, among other things, Anki's own FSRS state.
    pub data: String,
}

impl AnkiCard {
    /// The card's own deck: a card moved into a filtered deck keeps its home deck in `odid`.
    pub fn deck_home(&self) -> i64 {
        if self.odid != 0 { self.odid } else { self.did }
    }
}

/// A `notes` row. `flds` is split on the 0x1f separator; the derived `sfld` column is not carried.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnkiNote {
    pub id: i64,
    pub guid: String,
    pub mid: i64,
    /// Column `mod`, in seconds.
    pub mod_secs: i64,
    pub usn: i64,
    /// The stored text, space-separated with surrounding spaces, verbatim.
    pub tags: String,
    pub fields: Vec<String>,
    pub csum: i64,
    pub flags: i64,
    pub data: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnkiDeckKind {
    Normal,
    Filtered,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnkiDeck {
    pub id: i64,
    /// As stored: components separated by 0x1f.
    pub name: String,
    pub mtime_secs: i64,
    pub usn: i64,
    pub kind: AnkiDeckKind,
}

impl AnkiDeck {
    /// The name as Anki shows it, components joined by `::`.
    pub fn name_human(&self) -> String {
        self.name.replace('\u{1f}', "::")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnkiNotetypeKind {
    Normal,
    Cloze,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnkiField {
    pub ord: i64,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnkiTemplate {
    pub ord: i64,
    pub name: String,
    pub q_format: String,
    pub a_format: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnkiNotetype {
    pub id: i64,
    pub name: String,
    pub mtime_secs: i64,
    pub usn: i64,
    pub kind: AnkiNotetypeKind,
    pub css: String,
    pub fields: Vec<AnkiField>,
    pub templates: Vec<AnkiTemplate>,
}

/// Everything read from one collection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnkiContent {
    /// `col.ver`.
    pub schema_version: i64,
    pub revlog: Vec<AnkiRevlog>,
    pub cards: Vec<AnkiCard>,
    pub notes: Vec<AnkiNote>,
    pub decks: Vec<AnkiDeck>,
    pub notetypes: Vec<AnkiNotetype>,
    /// Number of `graves` rows (deletions not yet synced).
    pub graves: u64,
}

/// Protobuf messages for the blobs Anki stores, declared with only the fields we read. Field numbers are from Anki's `proto/anki/notetypes.proto` and `decks.proto`; prost skips the others.
mod proto {
    /// `Notetype.Config`, stored in `notetypes.config`.
    #[derive(Clone, PartialEq, prost::Message)]
    pub struct NotetypeConfig {
        #[prost(int32, tag = "1")]
        pub kind: i32,
        #[prost(string, tag = "3")]
        pub css: String,
    }

    /// `Notetype.Template.Config`, stored in `templates.config`.
    #[derive(Clone, PartialEq, prost::Message)]
    pub struct TemplateConfig {
        #[prost(string, tag = "1")]
        pub q_format: String,
        #[prost(string, tag = "2")]
        pub a_format: String,
    }

    /// `Deck.KindContainer`, stored in `decks.kind`. The deck specifics themselves are not read.
    #[derive(Clone, PartialEq, prost::Message)]
    pub struct DeckKindContainer {
        #[prost(oneof = "DeckKind", tags = "1, 2")]
        pub kind: Option<DeckKind>,
    }

    #[derive(Clone, PartialEq, prost::Oneof)]
    pub enum DeckKind {
        #[prost(message, tag = "1")]
        Normal(Empty),
        #[prost(message, tag = "2")]
        Filtered(Empty),
    }

    #[derive(Clone, PartialEq, prost::Message)]
    pub struct Empty {}
}

/// Anki's table layout at schema 18: the statements an Anki collection file holds in its `sqlite_master`, one per line. The one copy: a deck import into a store with no import starts from an empty collection built from it (`deck_import`), and the tests build their collections from it.
pub const ANKI_SCHEMA_18: &str = "
CREATE TABLE col (id integer PRIMARY KEY, crt integer NOT NULL, mod integer NOT NULL, scm integer NOT NULL, ver integer NOT NULL, dty integer NOT NULL, usn integer NOT NULL, ls integer NOT NULL, conf text NOT NULL, models text NOT NULL, decks text NOT NULL, dconf text NOT NULL, tags text NOT NULL);
CREATE TABLE notes (id integer PRIMARY KEY, guid text NOT NULL, mid integer NOT NULL, mod integer NOT NULL, usn integer NOT NULL, tags text NOT NULL, flds text NOT NULL, sfld integer NOT NULL, csum integer NOT NULL, flags integer NOT NULL, data text NOT NULL);
CREATE TABLE cards (id integer PRIMARY KEY, nid integer NOT NULL, did integer NOT NULL, ord integer NOT NULL, mod integer NOT NULL, usn integer NOT NULL, type integer NOT NULL, queue integer NOT NULL, due integer NOT NULL, ivl integer NOT NULL, factor integer NOT NULL, reps integer NOT NULL, lapses integer NOT NULL, left integer NOT NULL, odue integer NOT NULL, odid integer NOT NULL, flags integer NOT NULL, data text NOT NULL);
CREATE TABLE revlog (id integer PRIMARY KEY, cid integer NOT NULL, usn integer NOT NULL, ease integer NOT NULL, ivl integer NOT NULL, lastIvl integer NOT NULL, factor integer NOT NULL, time integer NOT NULL, type integer NOT NULL);
CREATE INDEX ix_notes_usn ON notes (usn);
CREATE INDEX ix_cards_usn ON cards (usn);
CREATE INDEX ix_revlog_usn ON revlog (usn);
CREATE INDEX ix_cards_nid ON cards (nid);
CREATE INDEX ix_cards_sched ON cards (did, queue, due);
CREATE INDEX ix_revlog_cid ON revlog (cid);
CREATE INDEX ix_notes_csum ON notes (csum);
CREATE TABLE deck_config (id integer PRIMARY KEY NOT NULL, name text NOT NULL COLLATE unicase, mtime_secs integer NOT NULL, usn integer NOT NULL, config blob NOT NULL);
CREATE TABLE config (KEY text NOT NULL PRIMARY KEY, usn integer NOT NULL, mtime_secs integer NOT NULL, val blob NOT NULL) without rowid;
CREATE TABLE fields (ntid integer NOT NULL, ord integer NOT NULL, name text NOT NULL COLLATE unicase, config blob NOT NULL, PRIMARY KEY (ntid, ord)) without rowid;
CREATE UNIQUE INDEX idx_fields_name_ntid ON fields (name, ntid);
CREATE TABLE templates (ntid integer NOT NULL, ord integer NOT NULL, name text NOT NULL COLLATE unicase, mtime_secs integer NOT NULL, usn integer NOT NULL, config blob NOT NULL, PRIMARY KEY (ntid, ord)) without rowid;
CREATE UNIQUE INDEX idx_templates_name_ntid ON templates (name, ntid);
CREATE INDEX idx_templates_usn ON templates (usn);
CREATE TABLE notetypes (id integer NOT NULL PRIMARY KEY, name text NOT NULL COLLATE unicase, mtime_secs integer NOT NULL, usn integer NOT NULL, config blob NOT NULL);
CREATE UNIQUE INDEX idx_notetypes_name ON notetypes (name);
CREATE INDEX idx_notetypes_usn ON notetypes (usn);
CREATE TABLE decks (id integer PRIMARY KEY NOT NULL, name text NOT NULL COLLATE unicase, mtime_secs integer NOT NULL, usn integer NOT NULL, common blob NOT NULL, kind blob NOT NULL);
CREATE UNIQUE INDEX idx_decks_name ON decks (name);
CREATE INDEX idx_notes_mid ON notes (mid);
CREATE INDEX idx_cards_odid ON cards (odid) WHERE odid != 0;
CREATE TABLE tags (tag text NOT NULL PRIMARY KEY COLLATE unicase, usn integer NOT NULL, collapsed boolean NOT NULL, config blob NULL) without rowid;
CREATE TABLE graves (oid integer NOT NULL, type integer NOT NULL, usn integer NOT NULL, PRIMARY KEY (oid, type)) WITHOUT ROWID;
CREATE INDEX idx_graves_pending ON graves (usn);
";

/// The one Anki schema version this reader understands.
pub const ANKI_SCHEMA_SUPPORTED: i64 = 18;

// Characters left unescaped in a SQLite URI path; everything else, notably `?`, `#`, `%` and space, is percent-encoded.
const URI_PATH_PLAIN: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'/')
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'~');

fn path_utf8(path: &Path) -> Result<&str, Error> {
    path.to_str().ok_or_else(|| {
        ErrorUser::PathNotUtf8 {
            path: path.to_path_buf(),
        }
        .into()
    })
}

/// Resolves the collection path the user gave to the file actually read, refusing one that does not exist or is not a file. Every later check and the copy use this path, so a symbolic link cannot hide a journal beside the real file.
pub(crate) fn anki_source_canonical(path: &Path) -> Result<PathBuf, Error> {
    let canonical = match std::fs::canonicalize(path) {
        Ok(canonical) => canonical,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(ErrorUser::AnkiMissing {
                path: path.to_path_buf(),
            }
            .into());
        }
        Err(error) => return Err(crate::error::io_error(path)(error)),
    };
    if !canonical.is_file() {
        return Err(ErrorUser::AnkiMissing {
            path: path.to_path_buf(),
        }
        .into());
    }
    Ok(canonical)
}

/// What can be observed of a collection file from outside, to tell whether it changed meanwhile.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct AnkiSourceState {
    len: u64,
    modified: SystemTime,
}

/// Refuses a collection with a WAL or rollback journal beside it: `immutable=1` would silently ignore the journal's contents, and its presence means Anki is running or crashed mid-write. `canonical` must come from `anki_source_canonical`.
pub(crate) fn anki_source_check(canonical: &Path) -> Result<AnkiSourceState, Error> {
    for suffix in ["-wal", "-journal"] {
        let mut name = canonical.as_os_str().to_owned();
        name.push(suffix);
        let journal = PathBuf::from(name);
        if journal
            .try_exists()
            .map_err(crate::error::io_error(&journal))?
        {
            return Err(ErrorUser::AnkiOpen {
                path: canonical.to_path_buf(),
                detail: format!("{} exists", journal.display()),
            }
            .into());
        }
    }
    let metadata = std::fs::metadata(canonical).map_err(crate::error::io_error(canonical))?;
    Ok(AnkiSourceState {
        len: metadata.len(),
        modified: metadata
            .modified()
            .map_err(crate::error::io_error(canonical))?,
    })
}

/// Opens a database file strictly read-only: `immutable=1` makes SQLite take no locks and create or touch no `-wal`, `-shm` or `-journal` file beside it. It also makes SQLite ignore any such file, so callers check first with `anki_source_check`.
pub(crate) fn sqlite_open_immutable(canonical: &Path) -> Result<Connection, Error> {
    let uri = format!(
        "file:{}?immutable=1",
        utf8_percent_encode(path_utf8(canonical)?, URI_PATH_PLAIN)
    );
    Ok(Connection::open_with_flags(
        uri,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI,
    )?)
}

fn unicase_compare(a: &str, b: &str) -> Ordering {
    unicase::UniCase::new(a).cmp(&unicase::UniCase::new(b))
}

/// Anki declares several name columns `COLLATE unicase` (case-insensitive, Unicode-aware); SQLite refuses to use their indexes, including in `integrity_check`, until a collation of that name exists. This is the comparison Anki registers, from the same pinned version of the `unicase` crate.
pub(crate) fn collation_unicase_register(connection: &Connection) -> Result<(), Error> {
    Ok(connection.create_collation("unicase", unicase_compare)?)
}

fn value_kind(value: ValueRef) -> &'static str {
    match value {
        ValueRef::Null => "NULL",
        ValueRef::Integer(_) => "an integer",
        ValueRef::Real(_) => "a real number",
        ValueRef::Text(_) => "text",
        ValueRef::Blob(_) => "a blob",
    }
}

/// One row being read, with what is needed to name a bad cell.
struct Cells<'a> {
    path: &'a Path,
    table: &'static str,
    row: &'a Row<'a>,
}

impl Cells<'_> {
    /// The row's key for messages: the first column, whatever it holds.
    fn key(&self) -> String {
        match self.row.get_ref(0) {
            Ok(ValueRef::Integer(value)) => value.to_string(),
            Ok(other) => format!("with key {}", value_kind(other)),
            Err(error) => format!("unreadable ({error})"),
        }
    }

    fn refuse(&self, column: &str, found: ValueRef, expected: &str) -> Error {
        ErrorUser::AnkiCell {
            path: self.path.to_path_buf(),
            table: self.table.to_string(),
            key: self.key(),
            column: column.to_string(),
            problem: format!("holds {} where Anki writes {expected}", value_kind(found)),
        }
        .into()
    }

    fn int(&self, index: usize, column: &str) -> Result<i64, Error> {
        match self.row.get_ref(index)? {
            ValueRef::Integer(value) => Ok(value),
            other => Err(self.refuse(column, other, "an integer")),
        }
    }

    fn text(&self, index: usize, column: &str) -> Result<String, Error> {
        match self.row.get_ref(index)? {
            ValueRef::Text(bytes) => match std::str::from_utf8(bytes) {
                Ok(text) => Ok(text.to_string()),
                Err(_) => Err(self.refuse(column, ValueRef::Text(bytes), "UTF-8 text")),
            },
            other => Err(self.refuse(column, other, "text")),
        }
    }

    fn blob(&self, index: usize, column: &str) -> Result<Vec<u8>, Error> {
        match self.row.get_ref(index)? {
            ValueRef::Blob(bytes) => Ok(bytes.to_vec()),
            other => Err(self.refuse(column, other, "a blob")),
        }
    }
}

/// A read-only handle on a collection file at rest, such as a decompressed snapshot or a closed Anki profile.
pub struct AnkiCollection {
    path: PathBuf,
    connection: Connection,
}

impl AnkiCollection {
    /// Opens a collection without writing anything beside it; refuses one that has a journal beside it (see `anki_source_check`).
    pub fn open(path: &Path) -> Result<AnkiCollection, Error> {
        let canonical = anki_source_canonical(path)?;
        anki_source_check(&canonical)?;
        let connection = sqlite_open_immutable(&canonical)?;
        collation_unicase_register(&connection)?;
        Ok(AnkiCollection {
            path: canonical,
            connection,
        })
    }

    fn format_error(&self, detail: String) -> Error {
        ErrorUser::AnkiFormat {
            path: self.path.clone(),
            detail,
        }
        .into()
    }

    pub fn schema_version(&self) -> Result<i64, Error> {
        let rows = self.rows("col", "SELECT ver FROM col", |cells| cells.int(0, "ver"))?;
        match rows.as_slice() {
            [version] => Ok(*version),
            _ => Err(self.format_error(format!("the col table has {} rows, not one", rows.len()))),
        }
    }

    pub fn content(&self) -> Result<AnkiContent, Error> {
        let schema_version = self.schema_version()?;
        if schema_version != ANKI_SCHEMA_SUPPORTED {
            return Err(ErrorUser::AnkiSchemaUnsupported {
                path: self.path.clone(),
                found: schema_version,
                supported: ANKI_SCHEMA_SUPPORTED,
            }
            .into());
        }
        let graves: i64 = self
            .connection
            .query_row("SELECT count(*) FROM graves", [], |row| row.get(0))?;
        Ok(AnkiContent {
            schema_version,
            revlog: self.revlog()?,
            cards: self.cards()?,
            notes: self.notes()?,
            decks: self.decks()?,
            notetypes: self.notetypes()?,
            graves: graves as u64,
        })
    }

    fn rows<T>(
        &self,
        table: &'static str,
        sql: &str,
        mut map: impl FnMut(&Cells) -> Result<T, Error>,
    ) -> Result<Vec<T>, Error> {
        self.rows_with(table, sql, [], &mut map)
    }

    fn rows_with<T, P: rusqlite::Params>(
        &self,
        table: &'static str,
        sql: &str,
        params: P,
        map: &mut impl FnMut(&Cells) -> Result<T, Error>,
    ) -> Result<Vec<T>, Error> {
        let mut statement = self.connection.prepare_cached(sql)?;
        let mut rows = statement.query(params)?;
        let mut out = Vec::new();
        while let Some(row) = rows.next()? {
            out.push(map(&Cells {
                path: &self.path,
                table,
                row,
            })?);
        }
        Ok(out)
    }

    fn revlog(&self) -> Result<Vec<AnkiRevlog>, Error> {
        self.rows(
            "revlog",
            "SELECT id, cid, usn, ease, ivl, lastIvl, factor, time, type FROM revlog ORDER BY id",
            |c| {
                Ok(AnkiRevlog {
                    id: c.int(0, "id")?,
                    cid: c.int(1, "cid")?,
                    usn: c.int(2, "usn")?,
                    ease: c.int(3, "ease")?,
                    ivl: c.int(4, "ivl")?,
                    last_ivl: c.int(5, "lastIvl")?,
                    factor: c.int(6, "factor")?,
                    time: c.int(7, "time")?,
                    kind: c.int(8, "type")?,
                })
            },
        )
    }

    fn cards(&self) -> Result<Vec<AnkiCard>, Error> {
        self.rows("cards", "SELECT id, nid, did, ord, mod, usn, type, queue, due, ivl, factor, reps, lapses, left, odue, odid, flags, data FROM cards ORDER BY id", |c| {
            Ok(AnkiCard {
                id: c.int(0, "id")?,
                nid: c.int(1, "nid")?,
                did: c.int(2, "did")?,
                ord: c.int(3, "ord")?,
                mod_secs: c.int(4, "mod")?,
                usn: c.int(5, "usn")?,
                kind: c.int(6, "type")?,
                queue: c.int(7, "queue")?,
                due: c.int(8, "due")?,
                ivl: c.int(9, "ivl")?,
                factor: c.int(10, "factor")?,
                reps: c.int(11, "reps")?,
                lapses: c.int(12, "lapses")?,
                left: c.int(13, "left")?,
                odue: c.int(14, "odue")?,
                odid: c.int(15, "odid")?,
                flags: c.int(16, "flags")?,
                data: c.text(17, "data")?,
            })
        })
    }

    fn notes(&self) -> Result<Vec<AnkiNote>, Error> {
        self.rows(
            "notes",
            "SELECT id, guid, mid, mod, usn, tags, flds, csum, flags, data FROM notes ORDER BY id",
            |c| {
                Ok(AnkiNote {
                    id: c.int(0, "id")?,
                    guid: c.text(1, "guid")?,
                    mid: c.int(2, "mid")?,
                    mod_secs: c.int(3, "mod")?,
                    usn: c.int(4, "usn")?,
                    tags: c.text(5, "tags")?,
                    fields: c
                        .text(6, "flds")?
                        .split('\u{1f}')
                        .map(str::to_string)
                        .collect(),
                    csum: c.int(7, "csum")?,
                    flags: c.int(8, "flags")?,
                    data: c.text(9, "data")?,
                })
            },
        )
    }

    fn decks(&self) -> Result<Vec<AnkiDeck>, Error> {
        self.rows(
            "decks",
            "SELECT id, name, mtime_secs, usn, kind FROM decks ORDER BY id",
            |c| {
                let id = c.int(0, "id")?;
                let container = proto::DeckKindContainer::decode(c.blob(4, "kind")?.as_slice())
                    .map_err(|error| {
                        self.format_error(format!("deck {id}: kind does not decode: {error}"))
                    })?;
                let kind = match container.kind {
                    Some(proto::DeckKind::Normal(_)) => AnkiDeckKind::Normal,
                    Some(proto::DeckKind::Filtered(_)) => AnkiDeckKind::Filtered,
                    None => return Err(self.format_error(format!("deck {id} has no kind"))),
                };
                Ok(AnkiDeck {
                    id,
                    name: c.text(1, "name")?,
                    mtime_secs: c.int(2, "mtime_secs")?,
                    usn: c.int(3, "usn")?,
                    kind,
                })
            },
        )
    }

    fn notetypes(&self) -> Result<Vec<AnkiNotetype>, Error> {
        let mut notetypes = self.rows(
            "notetypes",
            "SELECT id, name, mtime_secs, usn, config FROM notetypes ORDER BY id",
            |c| {
                let id = c.int(0, "id")?;
                let config = proto::NotetypeConfig::decode(c.blob(4, "config")?.as_slice())
                    .map_err(|error| {
                        self.format_error(format!(
                            "note type {id}: config does not decode: {error}"
                        ))
                    })?;
                let kind = match config.kind {
                    0 => AnkiNotetypeKind::Normal,
                    1 => AnkiNotetypeKind::Cloze,
                    other => {
                        return Err(
                            self.format_error(format!("note type {id} has unknown kind {other}"))
                        );
                    }
                };
                Ok(AnkiNotetype {
                    id,
                    name: c.text(1, "name")?,
                    mtime_secs: c.int(2, "mtime_secs")?,
                    usn: c.int(3, "usn")?,
                    kind,
                    css: config.css,
                    fields: Vec::new(),
                    templates: Vec::new(),
                })
            },
        )?;
        for notetype in &mut notetypes {
            notetype.fields = self.rows_with(
                "fields",
                "SELECT ord, name FROM fields WHERE ntid = ?1 ORDER BY ord",
                [notetype.id],
                &mut |c| {
                    Ok(AnkiField {
                        ord: c.int(0, "ord")?,
                        name: c.text(1, "name")?,
                    })
                },
            )?;
            let id = notetype.id;
            notetype.templates = self.rows_with(
                "templates",
                "SELECT ord, name, config FROM templates WHERE ntid = ?1 ORDER BY ord",
                [id],
                &mut |c| {
                    let ord = c.int(0, "ord")?;
                    let config = proto::TemplateConfig::decode(c.blob(2, "config")?.as_slice())
                        .map_err(|error| {
                            self.format_error(format!(
                                "note type {id} template {ord}: config does not decode: {error}"
                            ))
                        })?;
                    Ok(AnkiTemplate {
                        ord,
                        name: c.text(1, "name")?,
                        q_format: config.q_format,
                        a_format: config.a_format,
                    })
                },
            )?;
        }
        Ok(notetypes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uri_path_escapes_query_and_fragment_characters() {
        let encoded =
            utf8_percent_encode("/home/u/User 1/a?b#c%d.anki2", URI_PATH_PLAIN).to_string();
        assert_eq!(encoded, "/home/u/User%201/a%3Fb%23c%25d.anki2");
    }

    #[test]
    fn collation_unicase_is_registered_case_insensitive() {
        let connection = Connection::open_in_memory().unwrap();
        collation_unicase_register(&connection).unwrap();
        let (ordered, equal): (bool, bool) = connection
            .query_row(
                "SELECT 'a' < 'B' COLLATE unicase, 'Türkçe' = 'TÜRKÇE' COLLATE unicase",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert!(ordered && equal);
    }
}
