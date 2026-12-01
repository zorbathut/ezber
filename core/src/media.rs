//! Media: content-addressed blobs, and a manifest per import saying which name stood for which blob.
//!
//! - `media/<sha256>` — the bytes of one media file, named by their SHA-256. Written once to `tmp/`, synced and renamed into place; the directory is synced once per import, before the manifest that names the blobs is written. An existing blob is trusted when its size matches the file being imported, so a second import reads each file once (to hash it) and writes nothing; a blob damaged without changing size is not detected here.
//! - `media-manifests/<sha256>.json` — a persisted format (`MediaManifest`), named by the SHA-256 of its bytes and never rewritten.
//!
//! Media is read from Anki's media folder for the collection, `<collection file stem>.media` beside the collection file (`collection.media` for `collection.anki2`), and is only ever read there. **Every regular file** in it is stored, referenced by a renderable card or not, so that what an old snapshot's cards (unsupported ones included) referred to stays recoverable. Files are streamed, never held whole in memory. **No symbolic link is followed**: a link (or a directory, or any other special entry) in the folder is skipped and listed in the manifest, and a media folder that is itself a link counts as absent. A referenced name with no file is recorded as missing, not refused; so is every referenced name when the folder is absent.

use std::collections::BTreeSet;
use std::fs::File;
use std::io::{Read, Write};
#[cfg(unix)]
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::io_error;
use crate::store::{StorePaths, dir_sync, file_persist, file_persist_unsynced, file_temp};
use crate::store_file::FileKind;
use crate::template::{MediaUrl, MediaVersions};
use crate::{Error, ErrorUser};

/// The manifest format this program writes and the newest it reads. Format 1 listed only the referenced files that existed; format 2 lists every file, which names were referenced, and what was skipped.
pub const MEDIA_MANIFEST_FORMAT_VERSION: i64 = 2;

/// Which media file each name referred to at one import. A persisted format: fields by name, a field added later optional; fields this version does not know are ignored, which loses nothing since a manifest is never rewritten.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaManifest {
    pub format_version: i64,
    /// Every regular file of the media folder (in format 1, only the referenced ones), sorted by name.
    pub media: Vec<MediaManifestEntry>,
    /// Every local media name the renderable cards referenced, sorted; None in format 1, where `media` and `missing` together are the referenced names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub referenced: Option<Vec<String>>,
    /// Referenced names with no file, sorted.
    pub missing: Vec<String>,
    /// Entries of the folder not stored, sorted by name; empty in format 1.
    #[serde(default)]
    pub skipped: Vec<MediaSkipped>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaManifestEntry {
    pub name: String,
    /// Names the blob, `media/<sha256>`.
    pub sha256: String,
    pub size: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MediaSkipKind {
    /// A symbolic link: never followed.
    Symlink,
    Directory,
    /// A socket, pipe, device or anything else that is not a regular file.
    Other,
    /// A name that is not UTF-8, which no card can reference; `MediaSkipped::name` is then a lossy rendering.
    NameNotUtf8,
    /// A kind a later version wrote.
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaSkipped {
    pub name: String,
    pub kind: MediaSkipKind,
}

impl MediaManifest {
    /// Refuses what the reader would refuse: a format it does not read, names out of order, a name listed twice, missing names that are present or unreferenced.
    fn check(&self) -> Result<(), String> {
        if self.format_version > MEDIA_MANIFEST_FORMAT_VERSION || self.format_version < 1 {
            return Err(format!(
                "format version {} is not one this program reads (1 to {MEDIA_MANIFEST_FORMAT_VERSION})",
                self.format_version
            ));
        }
        let sorted_unique = |names: &[&str]| names.windows(2).all(|pair| pair[0] < pair[1]);
        let present: Vec<&str> = self.media.iter().map(|entry| entry.name.as_str()).collect();
        let missing: Vec<&str> = self.missing.iter().map(String::as_str).collect();
        let skipped: Vec<&str> = self
            .skipped
            .iter()
            .map(|entry| entry.name.as_str())
            .collect();
        let referenced: Vec<&str> = self
            .referenced
            .iter()
            .flatten()
            .map(String::as_str)
            .collect();
        for names in [&present, &missing, &skipped, &referenced] {
            if !sorted_unique(names) {
                return Err("names are not sorted and unique".to_string());
            }
        }
        if let Some(name) = missing
            .iter()
            .find(|name| present.binary_search(name).is_ok())
        {
            return Err(format!("{name:?} is listed both as present and missing"));
        }
        if self.referenced.is_some()
            && let Some(name) = missing
                .iter()
                .find(|name| referenced.binary_search(name).is_err())
        {
            return Err(format!("{name:?} is missing but not referenced"));
        }
        Ok(())
    }

    pub fn entry(&self, name: &str) -> Option<&MediaManifestEntry> {
        self.media
            .binary_search_by(|entry| entry.name.as_str().cmp(name))
            .ok()
            .map(|index| &self.media[index])
    }
}

/// Anki's media folder for a collection file: the file's path with the extension `media`.
pub fn media_dir_of(collection: &Path) -> PathBuf {
    collection.with_extension("media")
}

pub fn media_blob_path(paths: &StorePaths, sha256: &str) -> PathBuf {
    media_blob_in(&paths.media, sha256)
}

/// Where a stored file of content `sha256` lives in the media folder `media_dir`.
fn media_blob_in(media_dir: &Path, sha256: &str) -> PathBuf {
    media_dir.join(sha256)
}

pub fn media_manifest_path(paths: &StorePaths, sha256: &str) -> PathBuf {
    paths.media_manifests.join(format!("{sha256}.json"))
}

/// What importing media did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MediaImported {
    /// Whether the media folder existed as a directory (not a symbolic link).
    pub dir_present: bool,
    pub manifest_sha256: String,
    pub manifest: MediaManifest,
    /// Blobs written because the store did not hold their content (or held a damaged copy).
    pub stored_new: u64,
}

/// The SHA-256 and length of an open file's bytes, streamed, written to `copy` as they are read when it is given.
fn file_hash(
    path: &Path,
    mut file: File,
    mut copy: Option<&mut File>,
) -> Result<(String, u64), Error> {
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1 << 16];
    let mut size = 0u64;
    loop {
        let read = file.read(&mut buffer).map_err(io_error(path))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
        if let Some(copy) = copy.as_deref_mut() {
            copy.write_all(&buffer[..read]).map_err(io_error(path))?;
        }
        size += read as u64;
    }
    Ok((hex::encode(hasher.finalize()), size))
}

/// Opens a media file seen as a regular file, refusing it if what was opened is not that file: a symbolic link put in its place between the look and the open would otherwise be followed.
fn media_file_open(path: &Path, seen: &std::fs::Metadata) -> Result<File, Error> {
    let file = File::open(path).map_err(io_error(path))?;
    let opened = file.metadata().map_err(io_error(path))?;
    #[cfg(unix)]
    let same = opened.is_file() && opened.dev() == seen.dev() && opened.ino() == seen.ino();
    #[cfg(not(unix))]
    let same = opened.is_file() && opened.len() == seen.len();
    if !same {
        return Err(ErrorUser::MediaChanged {
            path: path.to_path_buf(),
        }
        .into());
    }
    Ok(file)
}

/// Stores every regular file of `media_dir` that the store lacks and writes the manifest. `referenced` are the names the renderable cards reference.
pub(crate) fn media_import(
    paths: &StorePaths,
    media_dir: &Path,
    referenced: &BTreeSet<String>,
) -> Result<MediaImported, Error> {
    let dir_present = match std::fs::symlink_metadata(media_dir) {
        Ok(metadata) if metadata.is_dir() => true,
        Ok(metadata) if metadata.file_type().is_symlink() => false,
        Ok(_) => {
            return Err(ErrorUser::MediaDirNotDirectory {
                path: media_dir.to_path_buf(),
            }
            .into());
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
        Err(error) => return Err(io_error(media_dir)(error)),
    };
    let mut files = Vec::new();
    let mut skipped = Vec::new();
    if dir_present {
        for entry in std::fs::read_dir(media_dir).map_err(io_error(media_dir))? {
            let entry = entry.map_err(io_error(media_dir))?;
            let file_name = entry.file_name();
            let Some(name) = file_name.to_str() else {
                skipped.push(MediaSkipped {
                    name: file_name.to_string_lossy().into_owned(),
                    kind: MediaSkipKind::NameNotUtf8,
                });
                continue;
            };
            let path = entry.path();
            // `symlink_metadata` describes the entry itself, never what a link points to.
            let metadata = std::fs::symlink_metadata(&path).map_err(io_error(&path))?;
            let kind = metadata.file_type();
            if kind.is_file() {
                files.push((name.to_string(), path, metadata));
            } else {
                skipped.push(MediaSkipped {
                    name: name.to_string(),
                    kind: if kind.is_symlink() {
                        MediaSkipKind::Symlink
                    } else if kind.is_dir() {
                        MediaSkipKind::Directory
                    } else {
                        MediaSkipKind::Other
                    },
                });
            }
        }
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    skipped.sort_by(|a, b| a.name.cmp(&b.name));
    let mut media = Vec::new();
    let mut stored_new = 0;
    for (name, path, seen) in files {
        let (sha256, size) = file_hash(&path, media_file_open(&path, &seen)?, None)?;
        if !media_blob_held(paths, &sha256, size)? {
            let mut temp = file_temp(paths, "media-", "")?;
            let (copied, _) = file_hash(
                &path,
                media_file_open(&path, &seen)?,
                Some(temp.as_file_mut()),
            )?;
            if copied != sha256 {
                return Err(ErrorUser::MediaChanged { path }.into());
            }
            media_blob_persist(paths, temp.into_temp_path(), &sha256)?;
            stored_new += 1;
        }
        media.push(MediaManifestEntry { name, sha256, size });
    }
    if stored_new > 0 {
        dir_sync(&paths.media)?;
    }
    let manifest = media_manifest_of(media, referenced, skipped);
    let manifest_sha256 = media_manifest_write(paths, &manifest)?;
    Ok(MediaImported {
        dir_present,
        manifest_sha256,
        manifest,
        stored_new,
    })
}

/// Whether the store holds the blob `sha256`, judged by its size alone (see the module documentation).
pub(crate) fn media_blob_held(paths: &StorePaths, sha256: &str, size: u64) -> Result<bool, Error> {
    let blob = media_blob_path(paths, sha256);
    match std::fs::metadata(&blob) {
        Ok(metadata) => Ok(metadata.len() == size),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(io_error(&blob)(error)),
    }
}

/// Syncs a scratch file holding the bytes of `sha256` and renames it into place as that blob, replacing a damaged one; the caller syncs `media/` once after its last blob.
pub(crate) fn media_blob_persist(
    paths: &StorePaths,
    temp: tempfile::TempPath,
    sha256: &str,
) -> Result<(), Error> {
    std::fs::create_dir_all(&paths.media).map_err(io_error(&paths.media))?;
    // Opened for writing: Windows syncs a file (`FlushFileBuffers`) only through a handle that may write it.
    std::fs::OpenOptions::new()
        .write(true)
        .open(&temp)
        .and_then(|file| file.sync_all())
        .map_err(io_error(&temp))?;
    file_persist_unsynced(temp, &media_blob_path(paths, sha256), true)
}

/// The manifest of the files `media` (sorted by name, each name once), for the names the renderable cards reference: those with no file are missing.
pub(crate) fn media_manifest_of(
    media: Vec<MediaManifestEntry>,
    referenced: &BTreeSet<String>,
    skipped: Vec<MediaSkipped>,
) -> MediaManifest {
    let missing = referenced
        .iter()
        .filter(|name| {
            media
                .binary_search_by(|entry| entry.name.as_str().cmp(name.as_str()))
                .is_err()
        })
        .cloned()
        .collect();
    MediaManifest {
        format_version: MEDIA_MANIFEST_FORMAT_VERSION,
        media,
        referenced: Some(referenced.iter().cloned().collect()),
        missing,
        skipped,
    }
}

/// A manifest's bytes as written, refused if the reader would refuse them.
pub(crate) fn media_manifest_bytes(manifest: &MediaManifest) -> Result<Vec<u8>, Error> {
    manifest.check().map_err(|detail| {
        Error::Internal(format!(
            "refusing to write a media manifest the reader rejects: {detail}"
        ))
    })?;
    let mut bytes = serde_json::to_vec_pretty(manifest)?;
    bytes.push(b'\n');
    Ok(bytes)
}

/// Writes a manifest under the hash of its bytes, unless it is held already; its hash.
pub(crate) fn media_manifest_write(
    paths: &StorePaths,
    manifest: &MediaManifest,
) -> Result<String, Error> {
    let bytes = media_manifest_bytes(manifest)?;
    let sha256 = hex::encode(Sha256::digest(&bytes));
    let target = media_manifest_path(paths, &sha256);
    if target.try_exists().map_err(io_error(&target))?
        && hex::encode(Sha256::digest(
            std::fs::read(&target).map_err(io_error(&target))?,
        )) == sha256
    {
        return Ok(sha256);
    }
    std::fs::create_dir_all(&paths.media_manifests).map_err(io_error(&paths.media_manifests))?;
    let mut temp = file_temp(paths, "manifest-", ".json")?;
    temp.as_file_mut()
        .write_all(&bytes)
        .map_err(io_error(temp.path()))?;
    temp.as_file().sync_all().map_err(io_error(temp.path()))?;
    file_persist(temp.into_temp_path(), &target, true)?;
    Ok(sha256)
}

/// Reads a stored manifest, checking that its bytes still hash to its name.
pub fn media_manifest_read(paths: &StorePaths, sha256: &str) -> Result<MediaManifest, Error> {
    let path = media_manifest_path(paths, sha256);
    let corrupt = |detail: String| -> Error {
        ErrorUser::MediaManifestUnusable {
            path: path.clone(),
            detail,
        }
        .into()
    };
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(ErrorUser::StoreFileMissing {
                kind: FileKind::Manifest,
                path,
            }
            .into());
        }
        Err(error) => return Err(io_error(&path)(error)),
    };
    let found = hex::encode(Sha256::digest(&bytes));
    if found != sha256 {
        return Err(corrupt(format!("its content hashes to {found}")));
    }
    media_manifest_parse(&bytes).map_err(corrupt)
}

/// Reads a manifest's bytes as the reader takes them; what is wrong, otherwise.
pub(crate) fn media_manifest_parse(bytes: &[u8]) -> Result<MediaManifest, String> {
    let manifest: MediaManifest =
        serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
    manifest.check()?;
    Ok(manifest)
}

/// Which stored file each media name of the latest import stands for: immutable and cheap to clone, for a media handler on another thread (such as a custom URI scheme) to use without the session. A snapshot: after an import, get a new one.
#[derive(Clone, Debug, Default)]
pub struct MediaResolver {
    versions: MediaVersions,
    media_dir: PathBuf,
}

impl MediaResolver {
    pub(crate) fn new(paths: &StorePaths, entries: Vec<MediaManifestEntry>) -> MediaResolver {
        MediaResolver {
            versions: MediaVersions::new(
                entries
                    .into_iter()
                    .map(|entry| (entry.name, entry.sha256))
                    .collect(),
            ),
            media_dir: paths.media.clone(),
        }
    }

    /// The stored content of each name, for media URLs that name it (`MediaBase::with_versions`).
    pub fn versions(&self) -> MediaVersions {
        self.versions.clone()
    }

    /// The stored file of a media name; None for a name the latest import holds no file for.
    pub fn resolve(&self, name: &str) -> Option<PathBuf> {
        self.versions
            .get(name)
            .map(|sha256| media_blob_in(&self.media_dir, sha256))
    }

    /// The stored file a media URL names (`MediaBase::media_from_url`): only when the latest import holds that very content for that name, so a URL from before an import that changed the name's file finds nothing rather than the new file.
    pub fn resolve_version(&self, media: &MediaUrl) -> Option<PathBuf> {
        (self.versions.get(&media.name) == Some(media.sha256.as_str()))
            .then(|| media_blob_in(&self.media_dir, &media.sha256))
    }
}
