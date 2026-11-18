//! The files import events name, as they travel between stores: each kind of file, by its name, read from and written to a store's directory without the store itself.
//!
//! Three kinds, a closed set (`FileKind`), each named by 64 lowercase hexadecimal digits of a SHA-256: a snapshot (`anki_snapshot`) by the hash of its collection uncompressed, a media manifest and a media file (`media`) by the hash of their bytes. A file is written only once it has been checked against its name (`file_check`), so a store holds no file another store sent damaged, and a file already held is left as it is.
//!
//! The functions here take the store's paths, not the store: they need no lock on the log and can run on any thread while a session is in use. A file appears under its name only complete (written to `tmp/` and renamed), and a snapshot or manifest is checked against its name again whenever it is read, so a reader never takes a half-written file. They are for use in the process holding the store open: opening a store sweeps `tmp/`.

use std::collections::BTreeSet;
use std::io::{Read, Write};
use std::path::PathBuf;

use sha2::{Digest, Sha256};

use crate::anki_snapshot::snapshot_path;
use crate::error::io_error;
use crate::event::{EventBody, EventImport, EventPayload};
use crate::media::{
    media_blob_path, media_manifest_parse, media_manifest_path, media_manifest_read,
};
use crate::store::{StorePaths, dir_sync, file_persist_unsynced, file_temp};
use crate::store_event::EventWire;
use crate::{Error, ErrorUser};

/// The kinds of file a store sends and receives. A closed set: what an import event names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FileKind {
    Snapshot,
    Manifest,
    Media,
}

/// The largest snapshot (compressed, as stored) a store sends and a server takes: a collection of hundreds of thousands of notes is a few hundred megabytes uncompressed, about a quarter of that stored. **[guess]**
pub const FILE_SNAPSHOT_SIZE_MAX: u64 = 256 << 20;
/// The largest media manifest a store sends and a server takes: about 150 bytes a file, so room for a media folder of a hundred thousand files and more.
pub const FILE_MANIFEST_SIZE_MAX: u64 = 32 << 20;
/// The largest media file a store sends and a server takes: above Anki's own limit for syncing a media file (100 MiB), so that what Anki syncs fits.
pub const FILE_MEDIA_SIZE_MAX: u64 = 128 << 20;
/// The most a snapshot may decompress to when it is checked, so that a small file cannot make its check write without end.
pub const FILE_SNAPSHOT_UNCOMPRESSED_MAX: u64 = 4 << 30;

impl FileKind {
    pub const ALL: [FileKind; 3] = [FileKind::Snapshot, FileKind::Manifest, FileKind::Media];

    /// The kind's name between stores and servers.
    pub fn word(self) -> &'static str {
        match self {
            FileKind::Snapshot => "snapshot",
            FileKind::Manifest => "manifest",
            FileKind::Media => "media",
        }
    }

    /// The kind `word` names; None for any other word.
    pub fn parse(word: &str) -> Option<FileKind> {
        FileKind::ALL.into_iter().find(|kind| kind.word() == word)
    }

    /// The largest file of the kind a store sends and a server takes.
    pub fn size_max(self) -> u64 {
        match self {
            FileKind::Snapshot => FILE_SNAPSHOT_SIZE_MAX,
            FileKind::Manifest => FILE_MANIFEST_SIZE_MAX,
            FileKind::Media => FILE_MEDIA_SIZE_MAX,
        }
    }

    /// The directory of the kind's files in a store, and the suffix after a name in it.
    fn place(self, paths: &StorePaths) -> (&std::path::Path, &'static str) {
        match self {
            FileKind::Snapshot => (&paths.snapshots, ".anki2.zst"),
            FileKind::Manifest => (&paths.media_manifests, ".json"),
            FileKind::Media => (&paths.media, ""),
        }
    }
}

impl std::fmt::Display for FileKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            FileKind::Snapshot => "snapshot",
            FileKind::Manifest => "media manifest",
            FileKind::Media => "media file",
        })
    }
}

/// One file by kind and name.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FileRef {
    pub kind: FileKind,
    pub name: String,
}

/// Whether `name` is a file name of any kind: 64 lowercase hexadecimal digits, so it can never step out of its directory.
pub fn file_name_valid(name: &str) -> bool {
    name.len() == 64
        && name
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Where the file of `kind` named `name` lives in a store; the name must be valid (`file_name_valid`).
pub fn file_path(paths: &StorePaths, kind: FileKind, name: &str) -> PathBuf {
    match kind {
        FileKind::Snapshot => snapshot_path(paths, name),
        FileKind::Manifest => media_manifest_path(paths, name),
        FileKind::Media => media_blob_path(paths, name),
    }
}

fn name_check(kind: FileKind, name: &str) -> Result<(), Error> {
    if file_name_valid(name) {
        return Ok(());
    }
    Err(ErrorUser::FileInvalid {
        kind,
        name: name.to_string(),
        detail: "the name is not 64 lowercase hexadecimal digits".to_string(),
    }
    .into())
}

/// The names of the files of `kind` the store holds, sorted. Anything else in their directory is left out.
pub fn files_held(paths: &StorePaths, kind: FileKind) -> Result<BTreeSet<String>, Error> {
    let (dir, suffix) = kind.place(paths);
    let mut names = BTreeSet::new();
    if !dir.try_exists().map_err(io_error(dir))? {
        return Ok(names);
    }
    for entry in std::fs::read_dir(dir).map_err(io_error(dir))? {
        let entry = entry.map_err(io_error(dir))?;
        let file_name = entry.file_name();
        let name = file_name
            .to_str()
            .and_then(|name| name.strip_suffix(suffix))
            .filter(|name| file_name_valid(name));
        if let Some(name) = name
            && entry.file_type().map_err(io_error(entry.path()))?.is_file()
        {
            names.insert(name.to_string());
        }
    }
    Ok(names)
}

/// The bytes of the file of `kind` named `name`, as stored.
pub fn file_read(paths: &StorePaths, kind: FileKind, name: &str) -> Result<Vec<u8>, Error> {
    name_check(kind, name)?;
    let path = file_path(paths, kind, name);
    match std::fs::read(&path) {
        Ok(bytes) => Ok(bytes),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            Err(ErrorUser::StoreFileMissing { kind, path }.into())
        }
        Err(error) => Err(io_error(&path)(error)),
    }
}

/// The SHA-256 of what `reader` gives, refusing more than `limit` bytes.
fn reader_sha256(mut reader: impl Read, limit: u64) -> Result<String, String> {
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1 << 16];
    let mut total = 0u64;
    loop {
        let read = reader
            .read(&mut buffer)
            .map_err(|error| error.to_string())?;
        if read == 0 {
            return Ok(hex::encode(hasher.finalize()));
        }
        total += read as u64;
        if total > limit {
            return Err(format!("its content is larger than {limit} bytes"));
        }
        hasher.update(&buffer[..read]);
    }
}

/// Whether `bytes` are the file of `kind` named `name`: a snapshot decompresses to content of that hash, as `anki_snapshot::snapshot_open` checks it; a manifest's bytes have that hash and read as a manifest, as `media::media_manifest_read` reads it; a media file's bytes have that hash. What is wrong, otherwise.
pub fn file_check(kind: FileKind, name: &str, bytes: &[u8]) -> Result<(), String> {
    if !file_name_valid(name) {
        return Err("the name is not 64 lowercase hexadecimal digits".to_string());
    }
    let found = match kind {
        FileKind::Snapshot => {
            let decoder = zstd::stream::read::Decoder::new(bytes)
                .map_err(|error| format!("it does not decompress: {error}"))?;
            reader_sha256(decoder, FILE_SNAPSHOT_UNCOMPRESSED_MAX)
                .map_err(|detail| format!("it does not decompress: {detail}"))?
        }
        FileKind::Manifest | FileKind::Media => hex::encode(Sha256::digest(bytes)),
    };
    if found != name {
        return Err(format!("its content hashes to {found}"));
    }
    if kind == FileKind::Manifest {
        media_manifest_parse(bytes)?;
    }
    Ok(())
}

/// What writing a file did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileWritten {
    New,
    /// The store held a file of that name already, which was left as it is.
    Held,
}

/// Stores `bytes` as the file of `kind` named `name`, once they check out against the name (`file_check`); a file of that name already held is left as it is.
pub fn file_write(
    paths: &StorePaths,
    kind: FileKind,
    name: &str,
    bytes: &[u8],
) -> Result<FileWritten, Error> {
    name_check(kind, name)?;
    let target = file_path(paths, kind, name);
    if target.try_exists().map_err(io_error(&target))? {
        return Ok(FileWritten::Held);
    }
    file_check(kind, name, bytes).map_err(|detail| ErrorUser::FileInvalid {
        kind,
        name: name.to_string(),
        detail,
    })?;
    let (dir, _) = kind.place(paths);
    std::fs::create_dir_all(dir).map_err(io_error(dir))?;
    let mut temp = file_temp(paths, kind.word(), "")?;
    temp.as_file_mut()
        .write_all(bytes)
        .map_err(io_error(temp.path()))?;
    temp.as_file().sync_all().map_err(io_error(temp.path()))?;
    match file_persist_unsynced(temp.into_temp_path(), &target, false) {
        Ok(()) => {}
        // Written meanwhile by another thread, with the same content since its name is its hash.
        Err(_) if target.try_exists().map_err(io_error(&target))? => {
            return Ok(FileWritten::Held);
        }
        Err(error) => return Err(error),
    }
    dir_sync(dir)?;
    Ok(FileWritten::New)
}

/// The files an import names: its snapshot, and its media manifest if it has one.
pub(crate) fn import_files(import: &EventImport) -> Vec<FileRef> {
    let mut files = vec![FileRef {
        kind: FileKind::Snapshot,
        name: import.snapshot_sha256.clone(),
    }];
    if let Some(manifest) = &import.media_manifest_sha256 {
        files.push(FileRef {
            kind: FileKind::Manifest,
            name: manifest.clone(),
        });
    }
    files
}

/// The files a store must hold before it merges `events`: each import's snapshot and media manifest. An import this version cannot read is left out, as the index leaves it out (`store::Store::imports`); the ledger reports it.
pub fn files_required(events: &[EventWire]) -> BTreeSet<FileRef> {
    events
        .iter()
        .filter(|event| event.kind == EventImport::KIND)
        .filter_map(
            |event| match EventBody::parse(&event.kind, &event.payload) {
                Ok(EventBody::Import(import)) => Some(import_files(&import)),
                _ => None,
            },
        )
        .flatten()
        .collect()
}

/// The media files a store wants of the import whose media manifest is `manifest_sha256`, by name, each with its size: those of the names its cards referenced. A manifest of format 1 lists only referenced names that had a file, so all of its files. A file no card references never leaves the store that imported it.
pub fn media_wanted(
    paths: &StorePaths,
    manifest_sha256: &str,
) -> Result<std::collections::BTreeMap<String, u64>, Error> {
    let manifest = media_manifest_read(paths, manifest_sha256)?;
    Ok(manifest
        .media
        .iter()
        .filter(|entry| match &manifest.referenced {
            Some(referenced) => referenced.binary_search(&entry.name).is_ok(),
            None => true,
        })
        .map(|entry| (entry.sha256.clone(), entry.size))
        .collect())
}
