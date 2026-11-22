//! Reading an Anki deck package (`.apkg`) of the current format, Anki's package version 3, as Anki writes it (`rslib/src/import_export/package/colpkg/export.rs`, `meta.rs`, `media.rs`; `proto/anki/import_export.proto`): a zip whose members are all stored uncompressed (Stored):
//!
//! - `meta`: protobuf `PackageMetadata`, whose field 1 is the version; 3 is the current format. A package without one is of the oldest format.
//! - `collection.anki21b`: zstd of a collection of schema 18.
//! - `collection.anki2`: a placeholder collection of one note, for Anki versions that cannot read the rest; not read.
//! - `media`: zstd of protobuf `MediaEntries`, a list of (name, size, SHA-1); entry `i` is the member named `i`, the zstd of that file's bytes.
//!
//! A package is third-party data. Everything is capped (`PackageLimits`) and checked before anything is merged: the file's size, the members (no more than the media list accounts for, no name twice, each stored uncompressed), every decompression through a bounded reader into a scratch file of the store, each media file's size and SHA-1 against its entry, the collection's schema (tables only, no view or trigger), its rows, its templates and notes (`package_content_check`). A media name is never used as a path: it must be a plain file name, NFC-normalised as Anki requires, and the file is stored under its SHA-256 like any media. Any mismatch refuses the package whole, saying what.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};

use prost::Message;
use rusqlite::Connection;
use sha2::{Digest, Sha256};
use unicode_normalization::is_nfc;

use crate::anki_read::{
    AnkiCollection, AnkiContent, AnkiNotetypeKind, anki_source_canonical,
    collation_unicase_register, sqlite_open_immutable,
};
use crate::anki_snapshot::{SnapshotCopy, sqlite_copy};
use crate::error::io_error;
use crate::store::{StorePaths, file_temp};
use crate::store_file::{
    FILE_MANIFEST_SIZE_MAX, FILE_MEDIA_SIZE_MAX, FILE_SNAPSHOT_SIZE_MAX,
    FILE_SNAPSHOT_UNCOMPRESSED_MAX,
};
use crate::template::{media_name_valid, template_nesting_too_deep};
use crate::{Error, ErrorUser};

/// Protobuf messages of the package, declared with only the fields read. Field numbers are from Anki's `proto/anki/import_export.proto`; prost skips the others (`legacy_zip_filename`, which Anki does not set when exporting).
mod proto {
    #[derive(Clone, PartialEq, prost::Message)]
    pub struct PackageMetadata {
        #[prost(int32, tag = "1")]
        pub version: i32,
    }

    #[derive(Clone, PartialEq, prost::Message)]
    pub struct MediaEntries {
        #[prost(message, repeated, tag = "1")]
        pub entries: Vec<MediaEntry>,
    }

    #[derive(Clone, PartialEq, prost::Message)]
    pub struct MediaEntry {
        #[prost(string, tag = "1")]
        pub name: String,
        #[prost(uint32, tag = "2")]
        pub size: u32,
        #[prost(bytes = "vec", tag = "3")]
        pub sha1: Vec<u8>,
    }
}

/// The package format this version reads: Anki's `VERSION_LATEST`.
pub const PACKAGE_FORMAT_LATEST: i32 = 3;

const MEMBER_META: &str = "meta";
const MEMBER_COLLECTION: &str = "collection.anki21b";
const MEMBER_PLACEHOLDER: &str = "collection.anki2";
const MEMBER_MEDIA: &str = "media";
/// The fixed members, beside the numbered media files.
const MEMBERS_FIXED: usize = 4;
/// The largest id a package's card, note, deck or note type may have: Anki's ids are milliseconds since the epoch, far below, and anything above 2^53 is no id Anki makes (nor one a JSON number keeps exactly).
pub const PACKAGE_ID_MAX: i64 = 1 << 53;
/// The largest a card's `due` may be either way: a position, a day number or a time in seconds, all far below.
pub const PACKAGE_DUE_ABS_MAX: i64 = 1 << 40;
/// The longest media name, in bytes: what a file name may be on the file systems Anki runs on.
pub const PACKAGE_MEDIA_NAME_BYTES_MAX: usize = 255;
/// `meta` holds one small integer.
const META_BYTES_MAX: u64 = 1024;

/// The tables of a collection that a deck import reads, with the columns it reads: each must be an ordinary table in the package (not a view or a virtual table), with those columns.
const PACKAGE_TABLES_READ: [(&str, &[&str]); 9] = [
    ("col", &["ver"]),
    (
        "notes",
        &[
            "id", "guid", "mid", "mod", "usn", "tags", "flds", "sfld", "csum", "flags", "data",
        ],
    ),
    (
        "cards",
        &[
            "id", "nid", "did", "ord", "mod", "usn", "type", "queue", "due", "ivl", "factor",
            "reps", "lapses", "left", "odue", "odid", "flags", "data",
        ],
    ),
    (
        "revlog",
        &[
            "id", "cid", "usn", "ease", "ivl", "lastIvl", "factor", "time", "type",
        ],
    ),
    (
        "decks",
        &["id", "name", "mtime_secs", "usn", "common", "kind"],
    ),
    ("notetypes", &["id", "name", "mtime_secs", "usn", "config"]),
    ("fields", &["ntid", "ord", "name", "config"]),
    (
        "templates",
        &["ntid", "ord", "name", "mtime_secs", "usn", "config"],
    ),
    ("graves", &["oid", "type", "usn"]),
];

/// How much of a package is taken. `DEFAULT` is far above any real deck; tests pass smaller ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PackageLimits {
    /// The `.apkg` file as a whole.
    pub file_bytes_max: u64,
    /// The collection member as stored (compressed).
    pub collection_bytes_max: u64,
    /// The collection decompressed.
    pub collection_uncompressed_max: u64,
    /// The media list, compressed and decompressed alike.
    pub media_list_bytes_max: u64,
    pub media_count_max: usize,
    /// Each media file decompressed.
    pub media_file_bytes_max: u64,
    /// All media files decompressed, together.
    pub media_total_bytes_max: u64,
    /// Rows of each table of the collection.
    pub table_rows_max: u64,
    /// Each template, question or answer, in bytes.
    pub template_bytes_max: usize,
    /// Each field of a note, in bytes.
    pub note_field_bytes_max: usize,
    /// All fields of a note together, in bytes.
    pub note_bytes_max: usize,
    /// A note type's CSS, which rendering processes in full.
    pub notetype_css_bytes_max: usize,
    /// The template text every card brings to render, its question and answer formats, summed over the package's cards: rendering runs at every index build on every device, and an older build cannot be protected from a package any other way.
    pub template_work_bytes_max: usize,
    /// The merged snapshot, compressed as stored and decompressed, and the merged media manifest: what every other device must fetch (`store_file`).
    pub snapshot_bytes_max: u64,
    pub snapshot_uncompressed_max: u64,
    pub manifest_bytes_max: u64,
}

impl PackageLimits {
    pub const DEFAULT: PackageLimits = PackageLimits {
        file_bytes_max: 8 << 30,
        // A merged snapshot must still travel between stores (`FILE_SNAPSHOT_SIZE_MAX`).
        collection_bytes_max: FILE_SNAPSHOT_SIZE_MAX,
        collection_uncompressed_max: 2 << 30,
        media_list_bytes_max: 32 << 20,
        media_count_max: 200_000,
        // The largest media file a store sends: what is imported must travel.
        media_file_bytes_max: FILE_MEDIA_SIZE_MAX,
        media_total_bytes_max: 8 << 30,
        table_rows_max: 10_000_000,
        // Anki's own templates are a few kilobytes; the longest shared decks' are tens.
        template_bytes_max: 1 << 20,
        // A field holds text and markup, its pictures as files; a megabyte is far beyond any.
        note_field_bytes_max: 1 << 20,
        note_bytes_max: 4 << 20,
        notetype_css_bytes_max: 1 << 20,
        template_work_bytes_max: 1 << 30,
        snapshot_bytes_max: FILE_SNAPSHOT_SIZE_MAX,
        snapshot_uncompressed_max: FILE_SNAPSHOT_UNCOMPRESSED_MAX,
        manifest_bytes_max: FILE_MANIFEST_SIZE_MAX,
    };
}

/// A media file of the package, checked and decompressed into a scratch file of the store.
pub struct PackageMedia {
    pub name: String,
    pub sha256: String,
    pub size: u64,
    pub(crate) file: tempfile::TempPath,
}

impl PackageMedia {
    /// The scratch file holding its bytes.
    pub fn path(&self) -> &Path {
        &self.file
    }
}

/// A package read and checked: its collection as a standalone scratch copy, what that collection holds, and its media.
pub struct AnkiPackage {
    /// The path the user gave, made absolute.
    pub source_path: String,
    /// The same with symbolic links resolved: the file actually read.
    pub source_path_canonical: String,
    pub file_name: String,
    /// Of the `.apkg` file's bytes.
    pub sha256: String,
    pub format: i32,
    pub(crate) collection: SnapshotCopy,
    pub content: AnkiContent,
    /// Sorted by name.
    pub media: Vec<PackageMedia>,
}

fn path_text(path: &Path) -> Result<String, Error> {
    Ok(path
        .to_str()
        .ok_or_else(|| ErrorUser::PathNotUtf8 {
            path: path.to_path_buf(),
        })?
        .to_string())
}

/// How decompressing a member into a file went, when the file could be written.
enum Decoded {
    Done(u64),
    /// More than the cap.
    TooLarge,
    /// Not a zstd stream, or a damaged one.
    Corrupt(String),
}

/// Decompresses the zstd stream `member` into `out`, stopping past `max` bytes, giving every piece written to `seen`. A failure to write is the environment's (`io_error`); anything about the stream is the package's.
fn zstd_decode_bounded(
    member: impl Read,
    max: u64,
    out: &mut impl Write,
    out_path: &Path,
    mut seen: impl FnMut(&[u8]),
) -> Result<Decoded, Error> {
    let mut decoder = match zstd::stream::read::Decoder::new(member) {
        Ok(decoder) => decoder,
        Err(error) => return Ok(Decoded::Corrupt(error.to_string())),
    };
    let mut buffer = vec![0u8; 1 << 16];
    let mut total = 0u64;
    loop {
        let read = match decoder.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => return Ok(Decoded::Corrupt(error.to_string())),
        };
        total += read as u64;
        if total > max {
            return Ok(Decoded::TooLarge);
        }
        seen(&buffer[..read]);
        out.write_all(&buffer[..read]).map_err(io_error(out_path))?;
    }
    Ok(Decoded::Done(total))
}

/// Whether `name` is a media name a package may give: a plain file name (`template::media_name_valid`) with no control character, NFC-normalised as Anki writes every name it exports.
fn package_media_name_valid(name: &str) -> bool {
    media_name_valid(name) && !name.chars().any(char::is_control) && is_nfc(name)
}

/// A deck package copied once into the store's scratch, with the SHA-256 of the bytes copied. Everything a deck import reads of the package is read from this copy (`package_read_copy`), so the hash describes exactly what is merged even if the file is rewritten in place meanwhile: the source is opened once, to copy it, and never again.
pub struct PackageCopy {
    /// The path the user gave, made absolute.
    given: PathBuf,
    /// The same with symbolic links resolved: the file copied.
    canonical: PathBuf,
    file_name: String,
    sha256: String,
    copy: tempfile::NamedTempFile,
}

impl PackageCopy {
    /// Of the bytes copied.
    pub fn sha256(&self) -> &str {
        &self.sha256
    }
}

/// Copies the deck package at `source` into a scratch file of the store at `paths`, hashing it as it goes, refused when larger than `limits.file_bytes_max`.
pub fn package_copy(
    paths: &StorePaths,
    source: &Path,
    limits: &PackageLimits,
) -> Result<PackageCopy, Error> {
    let given = std::path::absolute(source).map_err(io_error(source))?;
    let canonical = anki_source_canonical(source)?;
    let too_large = || -> Error {
        ErrorUser::PackageInvalid {
            path: canonical.clone(),
            detail: format!(
                "it is more than the {} bytes a package may be",
                limits.file_bytes_max
            ),
        }
        .into()
    };
    let file_name = canonical
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| ErrorUser::PathNotUtf8 {
            path: canonical.clone(),
        })?
        .to_string();
    let mut file = File::open(&canonical).map_err(io_error(&canonical))?;
    let file_bytes = file.metadata().map_err(io_error(&canonical))?.len();
    if file_bytes > limits.file_bytes_max {
        return Err(too_large());
    }
    let mut copy = file_temp(paths, "package-", ".apkg")?;
    let copy_path = copy.path().to_path_buf();
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1 << 16];
    let mut total = 0u64;
    // Bounded again while copying: the file may grow after its size was read.
    let mut reader = (&mut file).take(limits.file_bytes_max + 1);
    loop {
        let read = match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(io_error(&canonical)(error)),
        };
        total += read as u64;
        if total > limits.file_bytes_max {
            return Err(too_large());
        }
        hasher.update(&buffer[..read]);
        copy.write_all(&buffer[..read])
            .map_err(io_error(&copy_path))?;
    }
    copy.flush().map_err(io_error(&copy_path))?;
    Ok(PackageCopy {
        given,
        canonical,
        file_name,
        sha256: hex::encode(hasher.finalize()),
        copy,
    })
}

/// Reads and checks the deck package at `source`, decompressing it into scratch files of the store at `paths`; nothing else of the store is touched. `package_copy`, then `package_read_copy`.
pub fn package_read(
    paths: &StorePaths,
    source: &Path,
    limits: &PackageLimits,
) -> Result<AnkiPackage, Error> {
    package_read_copy(paths, package_copy(paths, source, limits)?, limits)
}

/// Reads and checks a package copied by `package_copy`, from the copy alone; the copy is removed once read.
pub fn package_read_copy(
    paths: &StorePaths,
    copied: PackageCopy,
    limits: &PackageLimits,
) -> Result<AnkiPackage, Error> {
    let PackageCopy {
        given,
        canonical,
        file_name,
        sha256,
        copy,
    } = copied;
    let invalid = |detail: String| -> Error {
        ErrorUser::PackageInvalid {
            path: canonical.clone(),
            detail,
        }
        .into()
    };
    let file = File::open(copy.path()).map_err(io_error(copy.path()))?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|error| invalid(format!("it is not a zip archive: {error}")))?;

    // Which format, before anything else: an older package is told so whatever else is in it.
    let members: Vec<Vec<u8>> = archive.file_names_raw().map(<[u8]>::to_vec).collect();
    let member_set: HashSet<&[u8]> = members.iter().map(Vec::as_slice).collect();
    let has = |name: &str| member_set.contains(name.as_bytes());
    if !has(MEMBER_META) {
        return Err(ErrorUser::PackageFormatOlder {
            path: canonical.clone(),
            format: "the legacy format, with no meta member".to_string(),
        }
        .into());
    }
    let meta = {
        let mut member = archive
            .by_name(MEMBER_META)
            .map_err(|error| invalid(format!("its meta member cannot be read: {error}")))?;
        let mut bytes = Vec::new();
        (&mut member)
            .take(META_BYTES_MAX + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| invalid(format!("its meta member cannot be read: {error}")))?;
        if bytes.len() as u64 > META_BYTES_MAX {
            return Err(invalid(format!(
                "its meta member is larger than {META_BYTES_MAX} bytes"
            )));
        }
        proto::PackageMetadata::decode(bytes.as_slice())
            .map_err(|error| invalid(format!("its meta member does not decode: {error}")))?
    };
    match meta.version {
        PACKAGE_FORMAT_LATEST => {}
        1 | 2 => {
            return Err(ErrorUser::PackageFormatOlder {
                path: canonical.clone(),
                format: format!("legacy package version {}", meta.version),
            }
            .into());
        }
        found => {
            return Err(ErrorUser::PackageFormatNewer {
                path: canonical.clone(),
                found,
                supported: PACKAGE_FORMAT_LATEST,
            }
            .into());
        }
    }

    if archive.len() > limits.media_count_max + MEMBERS_FIXED {
        return Err(invalid(format!(
            "it has {} members, more than its media could account for ({} files at most)",
            archive.len(),
            limits.media_count_max
        )));
    }
    if archive.has_duplicate_names() {
        return Err(invalid("two of its members have the same name".to_string()));
    }
    for (index, name) in members.iter().enumerate() {
        let member = archive
            .by_index_raw(index)
            .map_err(|error| invalid(format!("member {index} cannot be read: {error}")))?;
        if member.compression() != zip::CompressionMethod::Stored {
            return Err(invalid(format!(
                "member {:?} is compressed with {}, where Anki stores every member uncompressed",
                String::from_utf8_lossy(name),
                member.compression()
            )));
        }
    }
    for name in [MEMBER_COLLECTION, MEMBER_MEDIA] {
        if !has(name) {
            return Err(invalid(format!("it has no {name} member")));
        }
    }

    // The collection, decompressed, then copied as an import copies a collection, and checked.
    let collection_file = {
        let member = archive
            .by_name(MEMBER_COLLECTION)
            .map_err(|error| invalid(format!("its collection cannot be read: {error}")))?;
        if member.compressed_size() > limits.collection_bytes_max {
            return Err(invalid(format!(
                "its collection is {} bytes compressed, more than the {} taken",
                member.compressed_size(),
                limits.collection_bytes_max
            )));
        }
        let temp = file_temp(paths, "package-", ".anki2")?;
        {
            let mut writer = BufWriter::new(temp.as_file());
            match zstd_decode_bounded(
                member,
                limits.collection_uncompressed_max,
                &mut writer,
                temp.path(),
                |_| {},
            )? {
                Decoded::Done(_) => {}
                Decoded::TooLarge => {
                    return Err(invalid(format!(
                        "its collection decompresses to more than the {} bytes taken",
                        limits.collection_uncompressed_max
                    )));
                }
                Decoded::Corrupt(detail) => {
                    return Err(invalid(format!(
                        "its collection does not decompress: {detail}"
                    )));
                }
            }
            writer.flush().map_err(io_error(temp.path()))?;
        }
        temp.into_temp_path()
    };
    schema_check(&collection_file).map_err(invalid)?;
    let copy = file_temp(paths, "package-copy-", ".anki2")?.into_temp_path();
    sqlite_copy(&collection_file, &copy)?;
    drop(collection_file);
    let collection =
        SnapshotCopy::of_scratch(copy, path_text(&given)?, path_text(&canonical)?, &canonical)?;
    rows_check(collection.path(), limits.table_rows_max).map_err(invalid)?;
    let content =
        AnkiCollection::open(collection.path())?
            .content()
            .map_err(|error| match error {
                // Named by what is wrong, not by the scratch copy it was found in.
                Error::User(ErrorUser::AnkiCell {
                    table,
                    key,
                    column,
                    problem,
                    ..
                }) => invalid(format!(
                    "in its collection, table {table}, row {key}: column {column} {problem}"
                )),
                Error::User(ErrorUser::AnkiFormat { detail, .. }) => {
                    invalid(format!("in its collection, {detail}"))
                }
                other => other,
            })?;
    package_content_check(&content, limits).map_err(invalid)?;

    // The media list, then each file against its entry.
    let entries = {
        let member = archive
            .by_name(MEMBER_MEDIA)
            .map_err(|error| invalid(format!("its media list cannot be read: {error}")))?;
        if member.compressed_size() > limits.media_list_bytes_max {
            return Err(invalid(format!(
                "its media list is larger than the {} bytes taken",
                limits.media_list_bytes_max
            )));
        }
        let mut bytes = Vec::new();
        match zstd_decode_bounded(
            member,
            limits.media_list_bytes_max,
            &mut bytes,
            Path::new(MEMBER_MEDIA),
            |_| {},
        )? {
            Decoded::Done(_) => {}
            Decoded::TooLarge => {
                return Err(invalid(format!(
                    "its media list decompresses to more than the {} bytes taken",
                    limits.media_list_bytes_max
                )));
            }
            Decoded::Corrupt(detail) => {
                return Err(invalid(format!(
                    "its media list does not decompress: {detail}"
                )));
            }
        }
        proto::MediaEntries::decode(bytes.as_slice())
            .map_err(|error| invalid(format!("its media list does not decode: {error}")))?
            .entries
    };
    if entries.len() > limits.media_count_max {
        return Err(invalid(format!(
            "it lists {} media files, more than the {} taken",
            entries.len(),
            limits.media_count_max
        )));
    }
    let expected: HashSet<Vec<u8>> = [
        MEMBER_META,
        MEMBER_COLLECTION,
        MEMBER_PLACEHOLDER,
        MEMBER_MEDIA,
    ]
    .into_iter()
    .map(|name| name.as_bytes().to_vec())
    .chain((0..entries.len()).map(|index| index.to_string().into_bytes()))
    .collect();
    if let Some(member) = members.iter().find(|member| !expected.contains(*member)) {
        return Err(invalid(format!(
            "it has a member {:?}, which is neither a part Anki writes nor one of its {} media files",
            String::from_utf8_lossy(member),
            entries.len()
        )));
    }
    let mut names = HashSet::new();
    let mut total = 0u64;
    for (index, entry) in entries.iter().enumerate() {
        if entry.name.len() > PACKAGE_MEDIA_NAME_BYTES_MAX {
            return Err(invalid(format!(
                "media file {index} has a name of {} bytes, longer than the {PACKAGE_MEDIA_NAME_BYTES_MAX} a file name may be",
                entry.name.len()
            )));
        }
        if !package_media_name_valid(&entry.name) {
            return Err(invalid(format!(
                "media file {index} is named {:?}, which is not a plain file name in NFC",
                entry.name
            )));
        }
        if !names.insert(entry.name.as_str()) {
            return Err(invalid(format!(
                "the media name {:?} is listed twice",
                entry.name
            )));
        }
        if entry.sha1.len() != 20 {
            return Err(invalid(format!(
                "media file {:?} has a SHA-1 of {} bytes",
                entry.name,
                entry.sha1.len()
            )));
        }
        let size = u64::from(entry.size);
        if size > limits.media_file_bytes_max {
            return Err(invalid(format!(
                "media file {:?} is {size} bytes, more than the {} taken",
                entry.name, limits.media_file_bytes_max
            )));
        }
        total += size;
        if total > limits.media_total_bytes_max {
            return Err(invalid(format!(
                "its media files come to more than the {} bytes taken",
                limits.media_total_bytes_max
            )));
        }
        if !has(&index.to_string()) {
            return Err(invalid(format!(
                "media file {:?} (member {index}) is missing",
                entry.name
            )));
        }
    }
    let mut media = Vec::with_capacity(entries.len());
    for (index, entry) in entries.into_iter().enumerate() {
        let member = archive.by_name(&index.to_string()).map_err(|error| {
            invalid(format!(
                "media file {:?} (member {index}) cannot be read: {error}",
                entry.name
            ))
        })?;
        let temp = file_temp(paths, "package-media-", "")?;
        let mut sha1 = sha1::Sha1::new();
        let mut sha256 = Sha256::new();
        let decoded = {
            let mut writer = BufWriter::new(temp.as_file());
            let decoded = zstd_decode_bounded(
                member,
                u64::from(entry.size),
                &mut writer,
                temp.path(),
                |bytes| {
                    sha1.update(bytes);
                    sha256.update(bytes);
                },
            )?;
            writer.flush().map_err(io_error(temp.path()))?;
            decoded
        };
        let size = match decoded {
            Decoded::Done(size) => size,
            Decoded::TooLarge => {
                return Err(invalid(format!(
                    "media file {:?} is larger than the {} bytes its entry gives",
                    entry.name, entry.size
                )));
            }
            Decoded::Corrupt(detail) => {
                return Err(invalid(format!(
                    "media file {:?} does not decompress: {detail}",
                    entry.name
                )));
            }
        };
        if size != u64::from(entry.size) {
            return Err(invalid(format!(
                "media file {:?} is {size} bytes where its entry gives {}",
                entry.name, entry.size
            )));
        }
        if sha1.finalize().as_slice() != entry.sha1.as_slice() {
            return Err(invalid(format!(
                "media file {:?} does not have the SHA-1 its entry gives",
                entry.name
            )));
        }
        media.push(PackageMedia {
            name: entry.name,
            sha256: hex::encode(sha256.finalize()),
            size,
            file: temp.into_temp_path(),
        });
    }
    media.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(AnkiPackage {
        source_path: path_text(&given)?,
        source_path_canonical: path_text(&canonical)?,
        file_name,
        sha256,
        format: meta.version,
        collection,
        content,
        media,
    })
}

/// Refuses a collection file whose schema could run anything when read, or names a table read that is something else: no view or trigger at all, and each table read a table.
fn schema_check(file: &Path) -> Result<(), String> {
    let connection = sqlite_open_immutable(file).map_err(|error| error.to_string())?;
    let rows: Vec<(String, String, Option<String>)> = {
        let statement = connection.prepare("SELECT type, name, sql FROM sqlite_master");
        let mut statement = match statement {
            Ok(statement) => statement,
            Err(error) => return Err(format!("its collection is not a database: {error}")),
        };
        statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .and_then(|rows| rows.collect::<rusqlite::Result<Vec<_>>>())
            .map_err(|error| format!("its collection's schema cannot be read: {error}"))?
    };
    if let Some((kind, name, _)) = rows
        .iter()
        .find(|(kind, _, _)| kind == "view" || kind == "trigger")
    {
        return Err(format!(
            "its collection defines a {kind} ({name:?}), which no Anki collection has"
        ));
    }
    if let Some((_, name, _)) = rows.iter().find(|(kind, _, sql)| {
        kind == "table"
            && sql.as_deref().is_some_and(|sql| {
                sql.trim_start()
                    .to_ascii_uppercase()
                    .starts_with("CREATE VIRTUAL TABLE")
            })
    }) {
        return Err(format!(
            "its collection defines a virtual table ({name:?}), which no Anki collection has"
        ));
    }
    for (table, columns) in PACKAGE_TABLES_READ {
        if !rows
            .iter()
            .any(|(kind, name, _)| kind == "table" && name == table)
        {
            return Err(format!("its collection has no table {table}"));
        }
        let held: Vec<String> = connection
            .prepare(&format!("SELECT name FROM pragma_table_info('{table}')"))
            .and_then(|mut statement| {
                statement
                    .query_map([], |row| row.get(0))?
                    .collect::<rusqlite::Result<Vec<String>>>()
            })
            .map_err(|error| format!("its table {table} cannot be described: {error}"))?;
        if let Some(column) = columns
            .iter()
            .find(|column| !held.iter().any(|held| held == *column))
        {
            return Err(format!("its table {table} has no column {column}"));
        }
    }
    Ok(())
}

/// Refuses a collection with more than `max` rows in a table read.
fn rows_check(file: &Path, max: u64) -> Result<(), String> {
    let connection: Connection = sqlite_open_immutable(file).map_err(|error| error.to_string())?;
    collation_unicase_register(&connection).map_err(|error| error.to_string())?;
    for (table, _) in PACKAGE_TABLES_READ {
        let rows: i64 = connection
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
                row.get(0)
            })
            .map_err(|error| format!("its table {table} cannot be counted: {error}"))?;
        if rows as u64 > max {
            return Err(format!(
                "its table {table} has {rows} rows, more than the {max} taken"
            ));
        }
    }
    Ok(())
}

/// Refuses a package collection that does not hold together, or whose templates or notes an older build could not be kept safe from: an id that is not positive or above `PACKAGE_ID_MAX`, or given twice; a card's ord beyond what Anki stores or due beyond `PACKAGE_DUE_ABS_MAX`; a card whose note or home deck is absent, a note whose note type is absent or whose field count differs from its note type's, a note with no card, a card of a normal note type beyond its templates, a guid or a (note, ord) pair given twice, a template over the length cap or nested beyond `TEMPLATE_NESTING_MAX`, CSS over its cap, cards whose templates come to more than the work cap, a note field or a note over the size caps.
pub(crate) fn package_content_check(
    content: &AnkiContent,
    limits: &PackageLimits,
) -> Result<(), String> {
    // Ids first: every later check keys rows by them.
    for (what, ids) in [
        (
            "card",
            content
                .cards
                .iter()
                .map(|card| card.id)
                .collect::<Vec<i64>>(),
        ),
        ("note", content.notes.iter().map(|note| note.id).collect()),
        ("deck", content.decks.iter().map(|deck| deck.id).collect()),
        (
            "note type",
            content
                .notetypes
                .iter()
                .map(|notetype| notetype.id)
                .collect(),
        ),
    ] {
        let mut seen = HashSet::new();
        for id in ids {
            if !(1..=PACKAGE_ID_MAX).contains(&id) {
                return Err(format!(
                    "a {what} id {id} is not one Anki gives (1 to {PACKAGE_ID_MAX})"
                ));
            }
            if !seen.insert(id) {
                return Err(format!("the {what} id {id} is given twice"));
            }
        }
    }
    for card in &content.cards {
        if u16::try_from(card.ord).is_err() {
            return Err(format!(
                "card {} has ord {}, beyond any Anki stores",
                card.id, card.ord
            ));
        }
        if !(-PACKAGE_DUE_ABS_MAX..=PACKAGE_DUE_ABS_MAX).contains(&card.due) {
            return Err(format!(
                "card {} has due {}, beyond any Anki gives (at most {PACKAGE_DUE_ABS_MAX} either way)",
                card.id, card.due
            ));
        }
    }
    let decks: HashSet<i64> = content.decks.iter().map(|deck| deck.id).collect();
    let notetypes: HashMap<i64, _> = content
        .notetypes
        .iter()
        .map(|notetype| (notetype.id, notetype))
        .collect();
    let notes: HashMap<i64, _> = content.notes.iter().map(|note| (note.id, note)).collect();
    for notetype in &content.notetypes {
        if notetype.css.len() > limits.notetype_css_bytes_max {
            return Err(format!(
                "note type {:?} has CSS of {} bytes, more than the {} taken",
                notetype.name,
                notetype.css.len(),
                limits.notetype_css_bytes_max
            ));
        }
        for template in &notetype.templates {
            for (side, text) in [
                ("question", &template.q_format),
                ("answer", &template.a_format),
            ] {
                if text.len() > limits.template_bytes_max {
                    return Err(format!(
                        "note type {:?} has a {side} template of {} bytes, more than the {} taken",
                        notetype.name,
                        text.len(),
                        limits.template_bytes_max
                    ));
                }
                if template_nesting_too_deep(text) {
                    return Err(format!(
                        "note type {:?} has a {side} template whose conditionals nest more than {} deep",
                        notetype.name,
                        crate::template::TEMPLATE_NESTING_MAX
                    ));
                }
            }
        }
    }
    let mut guids = HashSet::new();
    for note in &content.notes {
        if !guids.insert(note.guid.as_str()) {
            return Err(format!("the guid {:?} is given to two notes", note.guid));
        }
        let Some(notetype) = notetypes.get(&note.mid) else {
            return Err(format!(
                "note {} has note type {}, which is not in the package",
                note.id, note.mid
            ));
        };
        if note.fields.len() != notetype.fields.len() {
            return Err(format!(
                "note {} has {} fields where its note type {:?} has {}",
                note.id,
                note.fields.len(),
                notetype.name,
                notetype.fields.len()
            ));
        }
        if let Some(field) = note
            .fields
            .iter()
            .find(|field| field.len() > limits.note_field_bytes_max)
        {
            return Err(format!(
                "note {} has a field of {} bytes, more than the {} taken",
                note.id,
                field.len(),
                limits.note_field_bytes_max
            ));
        }
        let bytes: usize = note.fields.iter().map(String::len).sum();
        if bytes > limits.note_bytes_max {
            return Err(format!(
                "note {}'s fields come to {bytes} bytes, more than the {} taken",
                note.id, limits.note_bytes_max
            ));
        }
    }
    let mut pairs = HashSet::new();
    let mut noted = HashSet::new();
    let mut work = 0usize;
    for card in &content.cards {
        let Some(note) = notes.get(&card.nid) else {
            return Err(format!(
                "card {} has note {}, which is not in the package",
                card.id, card.nid
            ));
        };
        if !decks.contains(&card.deck_home()) {
            return Err(format!(
                "card {} has home deck {}, which is not in the package",
                card.id,
                card.deck_home()
            ));
        }
        if !pairs.insert((card.nid, card.ord)) {
            return Err(format!(
                "note {} has two cards of ord {}",
                card.nid, card.ord
            ));
        }
        let notetype = notetypes[&note.mid];
        if notetype.kind == AnkiNotetypeKind::Normal
            && !notetype
                .templates
                .iter()
                .any(|template| template.ord == card.ord)
        {
            return Err(format!(
                "card {} has ord {}, beyond the templates of its note type {:?}",
                card.id, card.ord, notetype.name
            ));
        }
        noted.insert(card.nid);
        // What rendering the card takes: its template, as `anki_render` picks it.
        let template = match notetype.kind {
            AnkiNotetypeKind::Normal => notetype
                .templates
                .iter()
                .find(|template| template.ord == card.ord),
            AnkiNotetypeKind::Cloze => notetype.templates.first(),
        };
        work += template.map_or(0, |template| {
            template.q_format.len() + template.a_format.len()
        });
        if work > limits.template_work_bytes_max {
            return Err(format!(
                "its cards bring more than {} bytes of templates to render",
                limits.template_work_bytes_max
            ));
        }
    }
    if let Some(note) = content.notes.iter().find(|note| !noted.contains(&note.id)) {
        return Err(format!("note {} has no card in the package", note.id));
    }
    Ok(())
}

impl AnkiPackage {
    /// The scratch file of the package's collection, checked and standing alone.
    pub fn collection_path(&self) -> &Path {
        self.collection.path()
    }

    /// The canonical path, for messages.
    pub fn path(&self) -> PathBuf {
        PathBuf::from(&self.source_path_canonical)
    }
}
