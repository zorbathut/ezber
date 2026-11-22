//! Copying a live Anki collection into the content-addressed snapshot store, and opening stored snapshots.
//!
//! A snapshot is the whole collection file, switched to DELETE journal mode so it stands alone, named by the SHA-256 of those bytes and stored zstd-compressed as `snapshots/<sha256>.anki2.zst`. Storing the file whole makes import lossless by construction: graves, deck options, card state and anything not yet thought of are kept in Anki's own format.
//!
//! The source is never opened for writing, and never opened in a way that lets SQLite create or rewrite a `-wal` or `-shm` file beside it: see `sqlite_open_immutable`.
//!
//! The hash identifies the copy, not the collection's content alone. SQLite's backup and the journal-mode switch rewrite header fields of the copy (the file change counter at bytes 24–27, and the version-valid-for number and SQLite library version at bytes 92–99), and the library version is that of the SQLite bundled with this program. So an unchanged collection adds no new snapshot only while that library version stays the same; after an upgrade of the bundled SQLite the first import stores one more snapshot with identical content (every revlog row classified unchanged). This is deliberate: the stored file is exactly what SQLite produced, with nothing normalised.

use std::fs::File;
use std::io::{BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};

use rusqlite::Connection;
use rusqlite::backup::{Backup, StepResult};

use crate::anki_read::{
    ANKI_SCHEMA_SUPPORTED, AnkiCollection, anki_source_canonical, anki_source_check,
    collation_unicase_register, sqlite_open_immutable,
};
use crate::error::io_error;
use crate::store::{StorePaths, file_persist, file_sha256, file_temp};
use crate::store_file::FileKind;
use crate::{Error, ErrorUser};

// Snapshots are written once and kept forever; level 9 compresses a 4 MB collection to about a quarter in a fraction of a second.
const SNAPSHOT_ZSTD_LEVEL: i32 = 9;

pub fn snapshot_path(paths: &StorePaths, sha256: &str) -> PathBuf {
    paths.snapshots.join(format!("{sha256}.anki2.zst"))
}

/// A checked, standalone copy of a collection in the store's scratch directory, not yet stored.
pub(crate) struct SnapshotCopy {
    /// The source as the user gave it, made absolute.
    pub source_path: String,
    /// The file actually read, symbolic links resolved.
    pub source_path_canonical: String,
    pub sha256: String,
    file: tempfile::TempPath,
}

impl SnapshotCopy {
    pub fn path(&self) -> &Path {
        &self.file
    }
}

/// What storing a copy did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnapshotStored {
    New,
    /// A snapshot with this hash was already stored, and it checked out.
    Existing,
    /// A snapshot with this hash was stored but damaged; it was replaced by this copy.
    Replaced,
}

fn path_text(path: &Path) -> Result<String, Error> {
    Ok(path
        .to_str()
        .ok_or_else(|| ErrorUser::PathNotUtf8 {
            path: path.to_path_buf(),
        })?
        .to_string())
}

/// Copies the collection at `source` with SQLite's online backup and checks the copy: DELETE journal mode, schema version, integrity.
pub(crate) fn snapshot_copy(source: &Path, paths: &StorePaths) -> Result<SnapshotCopy, Error> {
    snapshot_copy_observed(source, paths, || {})
}

/// `snapshot_copy`, calling `after_copy` between the copy and the second look at the source, so a test can change the source there.
fn snapshot_copy_observed(
    source: &Path,
    paths: &StorePaths,
    after_copy: impl FnOnce(),
) -> Result<SnapshotCopy, Error> {
    let given = std::path::absolute(source).map_err(io_error(source))?;
    let source_path = path_text(&given)?;
    let canonical = anki_source_canonical(source)?;
    let source_path_canonical = path_text(&canonical)?;
    let before = anki_source_check(&canonical)?;
    let copy = file_temp(paths, "anki-", ".anki2")?.into_temp_path();
    sqlite_copy(&canonical, &copy)?;
    after_copy();
    if anki_source_check(&canonical)? != before {
        return Err(ErrorUser::AnkiOpen {
            path: canonical.clone(),
            detail: "the collection changed while it was being copied".to_string(),
        }
        .into());
    }
    SnapshotCopy::of_scratch(copy, source_path, source_path_canonical, &canonical)
}

/// Copies the database file `from`, opened immutable (see `sqlite_open_immutable`), whole into the scratch file `to`, with SQLite's online backup.
pub(crate) fn sqlite_copy(from: &Path, to: &Path) -> Result<(), Error> {
    let source = sqlite_open_immutable(from)?;
    let mut target = Connection::open(to)?;
    // A single step of all pages: `Connection::backup` would instead retry forever while busy. Neither side can be busy here: the immutable source takes no locks, and the destination is our own scratch file.
    match Backup::new(&source, &mut target)?.step(-1) {
        Ok(StepResult::Done) => {}
        Ok(other) => {
            return Err(Error::Internal(format!(
                "a backup step of all pages ended with {other:?}"
            )));
        }
        Err(error) if error.sqlite_error_code() == Some(rusqlite::ErrorCode::NotADatabase) => {
            return Err(ErrorUser::AnkiNotCollection {
                path: from.to_path_buf(),
                detail: error.to_string(),
            }
            .into());
        }
        Err(error) => return Err(error.into()),
    }
    target.close().map_err(|(_, error)| error)?;
    Ok(())
}

impl SnapshotCopy {
    /// Makes a scratch copy of a collection a snapshot to store: switched to DELETE journal mode so it stands alone, and checked to be a collection of the schema this version reads that passes SQLite's integrity check, then hashed. `named` is the file a refusal names.
    pub(crate) fn of_scratch(
        file: tempfile::TempPath,
        source_path: String,
        source_path_canonical: String,
        named: &Path,
    ) -> Result<SnapshotCopy, Error> {
        {
            let to = Connection::open(&file)?;
            collation_unicase_register(&to)?;
            let mode: String =
                to.query_row("PRAGMA journal_mode = delete", [], |row| row.get(0))?;
            if mode != "delete" {
                return Err(Error::Internal(format!(
                    "the copy stayed in journal mode {mode}"
                )));
            }
            let has_col: i64 = to.query_row(
                "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = 'col'",
                [],
                |row| row.get(0),
            )?;
            if has_col == 0 {
                return Err(ErrorUser::AnkiNotCollection {
                    path: named.to_path_buf(),
                    detail: "it has no col table".to_string(),
                }
                .into());
            }
            let version: rusqlite::types::Value =
                to.query_row("SELECT ver FROM col", [], |row| row.get(0))?;
            match version {
                rusqlite::types::Value::Integer(ANKI_SCHEMA_SUPPORTED) => {}
                rusqlite::types::Value::Integer(found) => {
                    return Err(ErrorUser::AnkiSchemaUnsupported {
                        path: named.to_path_buf(),
                        found,
                        supported: ANKI_SCHEMA_SUPPORTED,
                    }
                    .into());
                }
                other => {
                    return Err(ErrorUser::AnkiNotCollection {
                        path: named.to_path_buf(),
                        detail: format!("col.ver is {other:?}"),
                    }
                    .into());
                }
            }
            let report = {
                let mut statement = to.prepare("PRAGMA integrity_check")?;
                statement
                    .query_map([], |row| row.get::<_, String>(0))?
                    .collect::<rusqlite::Result<Vec<String>>>()?
            };
            if report != ["ok"] {
                return Err(ErrorUser::AnkiIntegrity {
                    path: named.to_path_buf(),
                    report: report.join("; "),
                }
                .into());
            }
            to.close().map_err(|(_, error)| error)?;
        }
        let sha256 = file_sha256(&file)?;
        Ok(SnapshotCopy {
            source_path,
            source_path_canonical,
            sha256,
            file,
        })
    }
}

/// Stores a copy under its hash. An existing file with that hash is verified, and replaced if it is damaged.
pub(crate) fn snapshot_store(
    paths: &StorePaths,
    copy: &SnapshotCopy,
) -> Result<SnapshotStored, Error> {
    let target = snapshot_path(paths, &copy.sha256);
    let outcome = if target.try_exists().map_err(io_error(&target))? {
        match snapshot_open(paths, &copy.sha256) {
            Ok(_) => return Ok(SnapshotStored::Existing),
            Err(Error::User(ErrorUser::SnapshotCorrupt { .. })) => SnapshotStored::Replaced,
            Err(other) => return Err(other),
        }
    } else {
        SnapshotStored::New
    };
    std::fs::create_dir_all(&paths.snapshots).map_err(io_error(&paths.snapshots))?;
    let compressed = file_temp(paths, "snapshot-", ".anki2.zst")?;
    {
        let mut reader = BufReader::new(File::open(copy.path()).map_err(io_error(copy.path()))?);
        let mut writer = BufWriter::new(compressed.as_file());
        zstd::stream::copy_encode(&mut reader, &mut writer, SNAPSHOT_ZSTD_LEVEL)
            .map_err(io_error(compressed.path()))?;
        writer.flush().map_err(io_error(compressed.path()))?;
    }
    compressed
        .as_file()
        .sync_all()
        .map_err(io_error(compressed.path()))?;
    file_persist(compressed.into_temp_path(), &target, true)?;
    Ok(outcome)
}

/// A stored snapshot decompressed to a temporary file, deleted when this is dropped.
pub struct SnapshotOpen {
    collection: AnkiCollection,
    file: tempfile::TempPath,
}

impl SnapshotOpen {
    pub fn collection(&self) -> &AnkiCollection {
        &self.collection
    }

    pub fn path(&self) -> &Path {
        &self.file
    }
}

/// Decompresses a stored snapshot and checks that its bytes still hash to its name. A snapshot missing is told apart from one damaged: a store copied without it, or restored without it, works again once it is put back.
pub fn snapshot_open(paths: &StorePaths, sha256: &str) -> Result<SnapshotOpen, Error> {
    let stored = snapshot_path(paths, sha256);
    let input = match File::open(&stored) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(ErrorUser::StoreFileMissing {
                kind: FileKind::Snapshot,
                path: stored,
            }
            .into());
        }
        Err(error) => return Err(io_error(&stored)(error)),
    };
    let decompressed = file_temp(paths, "snapshot-", ".anki2")?;
    {
        let mut writer = BufWriter::new(decompressed.as_file());
        if let Err(error) = zstd::stream::copy_decode(BufReader::new(input), &mut writer) {
            // A full disk shows up here too; only a failure to decode means the snapshot is damaged.
            return Err(match io_error(&stored)(error) {
                Error::Io { source, .. } => ErrorUser::SnapshotCorrupt {
                    path: stored,
                    detail: format!("it does not decompress: {source}"),
                }
                .into(),
                user => user,
            });
        }
        writer.flush().map_err(io_error(decompressed.path()))?;
    }
    let file = decompressed.into_temp_path();
    let found = file_sha256(&file)?;
    if found != sha256 {
        return Err(ErrorUser::SnapshotCorrupt {
            path: stored,
            detail: format!("its content hashes to {found}"),
        }
        .into());
    }
    let collection = AnkiCollection::open(&file)?;
    Ok(SnapshotOpen { collection, file })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_copy_refuses_a_source_that_changes_while_copied() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("collection.anki2");
        Connection::open(&source)
            .unwrap()
            .execute_batch("CREATE TABLE col (ver INTEGER); INSERT INTO col VALUES (18);")
            .unwrap();
        let paths = StorePaths::new(&root.path().join("data"));
        let result = snapshot_copy_observed(&source, &paths, || {
            let mut file = std::fs::OpenOptions::new()
                .append(true)
                .open(&source)
                .unwrap();
            file.write_all(&[0u8; 4096]).unwrap();
        });
        match result {
            Err(Error::User(ErrorUser::AnkiOpen { .. })) => {}
            Err(other) => panic!("wrong error: {other:?}"),
            Ok(_) => panic!("a source that changed during the copy must be refused"),
        }
    }
}
