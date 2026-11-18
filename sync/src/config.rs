//! A device's sync settings: `sync.json` in the store's directory, the server's URL and the device's token. Not part of the store's history: never in the event log, never in `backups/`, readable by its owner only.

use std::io::Write;
use std::path::PathBuf;

use ezber_core::store::StorePaths;
use serde::{Deserialize, Serialize};

use crate::http::server_url_check;
use crate::remote::SyncError;

/// The settings file's name in the store's directory.
pub const SYNC_CONFIG_FILE: &str = "sync.json";

/// A persisted format: fields by name; a key nothing reads is refused, so that a misspelt one is not quietly ignored.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SyncConfig {
    /// As `http::server_url_check` gives it.
    pub server_url: String,
    /// As `token_canonical` gives it.
    pub token: String,
}

/// A token as given (as `ezber-server token add` printed it, dashes and a line break included, or typed in capitals), as it is kept and sent: its letters and digits, lowercased. None when that leaves nothing that could be a token.
pub fn token_canonical(text: &str) -> Option<String> {
    let token: String = text
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .map(|c| c.to_ascii_lowercase())
        .collect();
    let base32 = token
        .bytes()
        .all(|b| b.is_ascii_lowercase() || (b'2'..=b'7').contains(&b));
    (!token.is_empty() && base32).then_some(token)
}

impl SyncConfig {
    /// Settings from what the user gave, checked: the URL by `http::server_url_check`, the token by `token_canonical`.
    pub fn new(server_url: &str, token_text: &str) -> Result<SyncConfig, SyncError> {
        let server_url = server_url_check(server_url)
            .map_err(|detail| SyncError::Config { detail })?
            .base;
        let token = token_canonical(token_text).ok_or_else(|| SyncError::Config {
            detail: "the token file holds no token: give the file holding what `ezber-server token add` printed".to_string(),
        })?;
        Ok(SyncConfig { server_url, token })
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
    SyncConfig::new(&config.server_url, &config.token).map_err(|error| SyncError::Config {
        detail: format!("{}: {error}", path.display()),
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
