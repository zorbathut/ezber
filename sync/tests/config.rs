//! A device's sync settings: kept beside the store, readable by their owner only, checked when written and when read.

use shuhari_core::store::StorePaths;
use shuhari_core::test_support::store_open;
use shuhari_sync::SyncError;
use shuhari_sync::config::{
    SyncConfig, sync_config_path, sync_config_read, sync_config_remove, sync_config_write,
};
use shuhari_sync::crypt::{MasterKey, PasswordKeys};

/// Keys as a sign-in gives them, made without stretching a password.
fn keys() -> (PasswordKeys, MasterKey) {
    (
        PasswordKeys::of_stretched(&[3; 64]),
        MasterKey::from_bytes([0xab; 32]),
    )
}

fn config(server_url: &str, user: &str) -> Result<SyncConfig, SyncError> {
    let (keys, master_key) = keys();
    SyncConfig::new(server_url, user, &keys, &master_key)
}

#[test]
fn settings_are_written_beside_the_store_for_its_owner_only_and_read_back() {
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("data");
    let paths = StorePaths::new(&data);
    let config = config("https://sync.example.org/", "phone").unwrap();
    assert_eq!(config.server_url, "https://sync.example.org");
    assert_eq!(config.user, "phone");
    let (keys, master_key) = keys();
    assert_eq!(*config.auth, *keys.auth_text());
    assert_eq!(config.master_key().bytes(), master_key.bytes());
    let shown = format!("{config:?}");
    assert!(
        !shown.contains(config.auth.as_str()) && !shown.contains(config.master_key.as_str()),
        "never in a debug print"
    );
    assert!(
        matches!(
            sync_config_write(&paths, &config),
            Err(SyncError::Config { .. })
        ),
        "no store yet"
    );
    assert!(!data.exists());
    drop(store_open(&data));
    sync_config_write(&paths, &config).unwrap();
    assert_eq!(sync_config_read(&paths).unwrap(), config);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(sync_config_path(&paths))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    let log = std::fs::read(&paths.log).unwrap();
    for secret in [config.auth.as_str(), config.master_key.as_str()] {
        assert!(
            !log.windows(secret.len())
                .any(|window| window == secret.as_bytes())
        );
    }
    assert!(
        std::fs::read_dir(&paths.tmp).unwrap().next().is_none(),
        "nothing left in tmp"
    );
    // Edited by hand: a key nothing reads, a URL no server has, a name no user has, keys not written as keys, or a field missing, is refused when read.
    let written = std::fs::read_to_string(sync_config_path(&paths)).unwrap();
    let edited = |from: &str, to: &str| {
        assert!(written.contains(from), "{from}");
        written.replace(from, to)
    };
    for text in [
        edited(r#""user": "phone","#, r#""user": "phone", "usr": "phone","#),
        edited("https://sync.example.org", "ftp://sync.example.org"),
        edited(r#""user": "phone""#, r#""user": "Phone""#),
        edited(config.auth.as_str(), "abc"),
        edited(
            config.master_key.as_str(),
            &config.master_key.to_uppercase(),
        ),
        edited(r#""user": "phone","#, ""),
    ] {
        std::fs::write(sync_config_path(&paths), &text).unwrap();
        assert!(
            matches!(sync_config_read(&paths), Err(SyncError::Config { .. })),
            "{text}"
        );
    }
    std::fs::remove_file(sync_config_path(&paths)).unwrap();
    assert!(matches!(
        sync_config_read(&paths),
        Err(SyncError::Config { .. })
    ));
}

/// A `sync.json` another version wrote (an older one holding the password, one from before the rename from Ezber holding keys made under the old labels, or a newer one) is refused with a message that says so and what to do, each told apart, whatever else it holds.
#[test]
fn settings_an_older_version_wrote_are_refused_as_such() {
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("data");
    let paths = StorePaths::new(&data);
    drop(store_open(&data));
    let fresh = config("https://sync.example.org", "phone").unwrap();
    sync_config_write(&paths, &fresh).unwrap();
    let current = sync_config_read(&paths).unwrap();
    assert_eq!(current, fresh);
    let mut messages = Vec::new();
    for text in [
        r#"{"server_url": "https://sync.example.org", "user": "phone", "password": "test-password"}"#,
        r#"{"format": 1, "server_url": "https://sync.example.org", "user": "phone", "password": "test-password"}"#,
    ] {
        std::fs::write(sync_config_path(&paths), text).unwrap();
        let Err(SyncError::Config { detail }) = sync_config_read(&paths) else {
            panic!("{text}")
        };
        assert!(!detail.contains("test-password"), "{detail}");
        messages.push(detail);
    }
    assert_eq!(messages[0], messages[1], "told alike");
    // Written before the rename from Ezber: its keys were made under the encryption's old labels.
    let mut before_rename = serde_json::to_value(&fresh).unwrap();
    before_rename["format"] = 2.into();
    std::fs::write(sync_config_path(&paths), before_rename.to_string()).unwrap();
    let Err(SyncError::Config { detail }) = sync_config_read(&paths) else {
        panic!("a file from before the rename is refused")
    };
    assert!(!detail.contains(&*fresh.auth), "{detail}");
    assert_ne!(
        detail, messages[0],
        "told apart from one holding the password"
    );
    messages.push(detail);
    // What it says to do works with the file still there: setting up again writes over it, and forgetting removes it.
    sync_config_write(&paths, &fresh).unwrap();
    assert_eq!(sync_config_read(&paths).unwrap(), fresh);
    std::fs::write(sync_config_path(&paths), before_rename.to_string()).unwrap();
    assert!(sync_config_remove(&paths).unwrap());
    std::fs::write(
        sync_config_path(&paths),
        r#"{"format": 3, "user": "phone"}"#,
    )
    .unwrap();
    let Err(SyncError::Config { detail }) = sync_config_read(&paths) else {
        panic!()
    };
    assert!(
        !messages.contains(&detail),
        "a damaged file of this version is told apart"
    );
    messages.push(detail);
    // One a newer version wrote is told as such, not as an older one's.
    let mut newer = serde_json::to_value(&fresh).unwrap();
    newer["format"] = 4.into();
    std::fs::write(sync_config_path(&paths), newer.to_string()).unwrap();
    let Err(SyncError::Config { detail }) = sync_config_read(&paths) else {
        panic!("a newer version's file is refused")
    };
    assert!(!messages.contains(&detail), "{detail}");
}

#[test]
fn a_server_url_and_a_user_name_are_checked_when_given() {
    for (url, user) in [
        ("https://sync.example.org", ""),
        ("https://sync.example.org", "a:b"),
        ("https://sync.example.org", "Phone"),
        ("ftp://sync.example.org", "phone"),
    ] {
        assert!(
            matches!(config(url, user), Err(SyncError::Config { .. })),
            "{url} {user:?}"
        );
    }
}

#[test]
fn removing_the_settings_leaves_the_store_and_says_whether_there_were_any() {
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("data");
    let paths = StorePaths::new(&data);
    drop(store_open(&data));
    sync_config_write(
        &paths,
        &config("https://sync.example.org", "phone").unwrap(),
    )
    .unwrap();
    assert!(sync_config_remove(&paths).unwrap());
    assert!(!sync_config_path(&paths).exists());
    assert!(paths.log.exists());
    assert!(!sync_config_remove(&paths).unwrap());
}
