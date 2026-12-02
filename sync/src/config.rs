//! A device's sync settings: `sync.json` in the store's directory, the server's URL, the user's name, the secret the device signs in with and the account's key. Not part of the store's history: never in the event log, never in `backups/`, readable by its owner only.

use std::io::Write;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use shuhari_core::store::StorePaths;

use zeroize::Zeroizing;

use crate::crypt::{MasterKey, PasswordKeys};
use crate::encrypted::EncryptedRemote;
use crate::http::{HttpTransport, server_url_check};
use crate::protocol::protocol_user_name_valid;
use crate::remote::SyncError;

/// The settings file's name in the store's directory.
pub const SYNC_CONFIG_FILE: &str = "sync.json";

/// The format of `sync.json` this version writes and reads. Format 1 held the password; format 2 held keys made under the encryption's labels from before the program was renamed from Ezber (`crypt`), which open nothing now.
pub const SYNC_CONFIG_FORMAT: u32 = 3;

/// A persisted format: fields by name; a key nothing reads is refused, so that a misspelt one is not quietly ignored. It holds no password: `auth`, by which the device signs in, and the account's key, either of which reads and writes the account's data.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SyncConfig {
    /// `SYNC_CONFIG_FORMAT`.
    pub format: u32,
    /// As `http::server_url_check` gives it.
    pub server_url: String,
    /// A user name (`protocol_user_name_valid`).
    pub user: String,
    /// `crypt::PasswordKeys::auth_text`: 64 lowercase hexadecimal digits.
    pub auth: Zeroizing<String>,
    /// The account's key (`crypt::MasterKey`), 64 lowercase hexadecimal digits.
    pub master_key: Zeroizing<String>,
}

// Never shows `auth` or the key, so that a debug print or a log cannot leak them.
impl std::fmt::Debug for SyncConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SyncConfig")
            .field("server_url", &self.server_url)
            .field("user", &self.user)
            .finish_non_exhaustive()
    }
}

/// Whether `text` is 64 lowercase hexadecimal digits, as a key is written.
fn key_text_valid(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The server's URL as `http::server_url_check` gives it, or what is wrong with it.
pub fn sync_server_url_check(server_url: &str) -> Result<String, SyncError> {
    Ok(server_url_check(server_url)
        .map_err(|detail| SyncError::Config { detail })?
        .base)
}

/// The user name, or what is wrong with it (`protocol_user_name_valid`).
pub fn sync_user_check(user: &str) -> Result<(), SyncError> {
    if protocol_user_name_valid(user) {
        return Ok(());
    }
    Err(SyncError::Config {
        detail: format!("{user:?} is not a user name: 1 to 32 lowercase letters, digits, - and _"),
    })
}

impl SyncConfig {
    /// Settings from a server's URL (`http::server_url_check`), a user name (`protocol_user_name_valid`) and the keys a sign-in gave.
    pub fn new(
        server_url: &str,
        user: &str,
        keys: &PasswordKeys,
        master_key: &MasterKey,
    ) -> Result<SyncConfig, SyncError> {
        let server_url = sync_server_url_check(server_url)?;
        sync_user_check(user)?;
        Ok(SyncConfig {
            format: SYNC_CONFIG_FORMAT,
            server_url,
            user: user.to_string(),
            auth: keys.auth_text(),
            master_key: Zeroizing::new(hex::encode(master_key.bytes())),
        })
    }

    /// The account's key.
    pub fn master_key(&self) -> MasterKey {
        let mut bytes = Zeroizing::new([0u8; 32]);
        hex::decode_to_slice(self.master_key.as_str(), &mut *bytes)
            .expect("checked when the settings were read or made");
        MasterKey::from_bytes(*bytes)
    }

    /// The way to the server these settings name, signed in.
    pub fn remote(&self) -> Result<EncryptedRemote<HttpTransport>, SyncError> {
        Ok(EncryptedRemote::new(
            HttpTransport::new(&self.server_url, &self.user, &self.auth)?,
            &self.master_key(),
        ))
    }

    /// Checks settings read from a file, which may have been edited by hand.
    fn check(&self) -> Result<(), String> {
        sync_server_url_check(&self.server_url).map_err(|error| error.to_string())?;
        sync_user_check(&self.user).map_err(|error| error.to_string())?;
        if !key_text_valid(&self.auth) || !key_text_valid(&self.master_key) {
            return Err("auth and master_key are each 64 lowercase hexadecimal digits".to_string());
        }
        Ok(())
    }
}

pub fn sync_config_path(paths: &StorePaths) -> PathBuf {
    paths.dir.join(SYNC_CONFIG_FILE)
}

/// The store's sync settings.
pub fn sync_config_read(paths: &StorePaths) -> Result<SyncConfig, SyncError> {
    let path = sync_config_path(paths);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => Zeroizing::new(text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(SyncError::Config {
                detail: format!(
                    "sync is not set up for {}; run `shuhari-cli sync-setup` first",
                    paths.dir.display()
                ),
            });
        }
        Err(error) => {
            return Err(SyncError::Config {
                detail: format!("{}: {error}", path.display()),
            });
        }
    };
    let unusable = |detail: String| SyncError::Config {
        detail: format!("{} is unusable: {detail}", path.display()),
    };
    let fields: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(&text).map_err(|error| unusable(error.to_string()))?;
    // Read apart first, so that another version's file is told as such, not as one with fields unknown.
    let refused = |detail: String| SyncError::Config {
        detail: format!("{} {detail}", path.display()),
    };
    match fields.get("format").and_then(serde_json::Value::as_u64) {
        Some(format) if format == u64::from(SYNC_CONFIG_FORMAT) => {}
        Some(2) => {
            return Err(refused(
                "was written by a version from before the program was renamed from Ezber, whose encryption this one does not read. The account has to be reset on the server once, for every device together (`shuhari-server user reset`); after that, each device forgets its sync settings and sets sync up again (on Home: Forget, then set up; or `shuhari-cli sync-setup`), and nothing else is deleted".to_string(),
            ));
        }
        Some(format) if format > u64::from(SYNC_CONFIG_FORMAT) => {
            return Err(refused(format!(
                "was written by a newer version (format {format}; this one reads {SYNC_CONFIG_FORMAT}); update this one"
            )));
        }
        _ => {
            return Err(refused(
                "was written by an older version, which kept the password there; set sync up again (`shuhari-cli sync-setup`, or on Home) and delete nothing else".to_string(),
            ));
        }
    }
    let config: SyncConfig = serde_json::from_value(serde_json::Value::Object(fields))
        .map_err(|error| unusable(error.to_string()))?;
    config.check().map_err(unusable)?;
    Ok(config)
}

/// Writes the store's sync settings, readable by their owner only (on Windows, as the folder they are in allows), in place of any there were. The store must exist: the settings sit beside its log.
pub fn sync_config_write(paths: &StorePaths, config: &SyncConfig) -> Result<(), SyncError> {
    let io = |error: std::io::Error| SyncError::Config {
        detail: format!("writing {}: {error}", sync_config_path(paths).display()),
    };
    if !paths.log_present().map_err(SyncError::Core)? {
        return Err(SyncError::Config {
            detail: format!("there is no store at {}", paths.dir.display()),
        });
    }
    std::fs::create_dir_all(&paths.tmp).map_err(io)?;
    let mut temp = tempfile::Builder::new()
        .prefix(&format!("{}sync-", shuhari_core::store::TMP_PREFIX))
        .tempfile_in(&paths.tmp)
        .map_err(io)?;
    // Mode 600 on Unix. Windows has no mode to set: there the file inherits its folder's access list. The app's own store is under the user's Local AppData, which only that user (and administrators) may read; an accepted limitation is a store put elsewhere with `SHUHARI_DATA_DIR`, in a folder others may read (one at the root of C: or of a second drive, say), whose `sync.json` they may then read too, the account's key with it.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        temp.as_file()
            .set_permissions(std::fs::Permissions::from_mode(0o600))
            .map_err(io)?;
    }
    let mut text = Zeroizing::new(
        serde_json::to_string_pretty(config).map_err(|error| SyncError::Core(error.into()))?,
    );
    text.push('\n');
    temp.write_all(text.as_bytes()).map_err(io)?;
    temp.as_file().sync_all().map_err(io)?;
    temp.persist(sync_config_path(paths))
        .map_err(|error| io(error.error))?;
    Ok(())
}

/// Removes the store's sync settings; whether there were any. The store and its events stay.
pub fn sync_config_remove(paths: &StorePaths) -> Result<bool, SyncError> {
    let path = sync_config_path(paths);
    match std::fs::remove_file(&path) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(SyncError::Config {
            detail: format!("removing {}: {error}", path.display()),
        }),
    }
}
