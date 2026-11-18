//! A device's sync settings: `sync.json` in the store's directory, the server's URL and the user's name and password. Not part of the store's history: never in the event log, never in `backups/`, readable by its owner only.

use std::io::Write;
use std::path::PathBuf;

use ezber_core::store::StorePaths;
use serde::{Deserialize, Serialize};

use crate::http::server_url_check;
use crate::protocol::{protocol_password_from_file, protocol_user_name_valid};
use crate::remote::SyncError;

/// The settings file's name in the store's directory.
pub const SYNC_CONFIG_FILE: &str = "sync.json";

/// A persisted format: fields by name; a key nothing reads is refused, so that a misspelt one is not quietly ignored.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SyncConfig {
    /// As `http::server_url_check` gives it.
    pub server_url: String,
    /// A user name (`protocol_user_name_valid`).
    pub user: String,
    pub password: String,
}

// Never shows the password, so that a debug print or a log cannot leak it.
impl std::fmt::Debug for SyncConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SyncConfig")
            .field("server_url", &self.server_url)
            .field("user", &self.user)
            .finish_non_exhaustive()
    }
}

impl SyncConfig {
    /// Settings from what the user gave, checked: the URL by `http::server_url_check`, the name by `protocol_user_name_valid`, the password as a password file holds it (`protocol_password_from_file`).
    pub fn new(server_url: &str, user: &str, password_text: &str) -> Result<SyncConfig, SyncError> {
        let server_url = server_url_check(server_url)
            .map_err(|detail| SyncError::Config { detail })?
            .base;
        if !protocol_user_name_valid(user) {
            return Err(SyncError::Config {
                detail: format!(
                    "{user:?} is not a user name: 1 to 32 lowercase letters, digits, - and _"
                ),
            });
        }
        let password =
            protocol_password_from_file(password_text).ok_or_else(|| SyncError::Config {
                detail: "the password is empty".to_string(),
            })?;
        Ok(SyncConfig {
            server_url,
            user: user.to_string(),
            password,
        })
    }
}

pub fn sync_config_path(paths: &StorePaths) -> PathBuf {
    paths.dir.join(SYNC_CONFIG_FILE)
}

/// The store's sync settings.
pub fn sync_config_read(paths: &StorePaths) -> Result<SyncConfig, SyncError> {
    let path = sync_config_path(paths);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(SyncError::Config {
                detail: format!(
                    "sync is not set up for {}; run `ezber-cli sync-setup` first",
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
    let config: SyncConfig = serde_json::from_str(&text).map_err(|error| SyncError::Config {
        detail: format!("{} is unusable: {error}", path.display()),
    })?;
    // Checked again as it is read: the file may have been edited by hand.
    SyncConfig::new(&config.server_url, &config.user, &config.password).map_err(|error| {
        SyncError::Config {
            detail: format!("{}: {error}", path.display()),
        }
    })
}

/// Writes the store's sync settings, readable by their owner only, in place of any there were. The store must exist: the settings sit beside its log.
pub fn sync_config_write(paths: &StorePaths, config: &SyncConfig) -> Result<(), SyncError> {
    let io = |error: std::io::Error| SyncError::Config {
        detail: format!("writing {}: {error}", sync_config_path(paths).display()),
    };
    if !paths.log.try_exists().map_err(io)? {
        return Err(SyncError::Config {
            detail: format!("there is no store at {}", paths.dir.display()),
        });
    }
    std::fs::create_dir_all(&paths.tmp).map_err(io)?;
    let mut temp = tempfile::Builder::new()
        .prefix(&format!("{}sync-", ezber_core::store::TMP_PREFIX))
        .tempfile_in(&paths.tmp)
        .map_err(io)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        temp.as_file()
            .set_permissions(std::fs::Permissions::from_mode(0o600))
            .map_err(io)?;
    }
    let mut text =
        serde_json::to_string_pretty(config).map_err(|error| SyncError::Core(error.into()))?;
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
