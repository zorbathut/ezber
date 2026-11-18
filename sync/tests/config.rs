//! A device's sync settings: kept beside the store, readable by their owner only, checked when written and when read.

use ezber_core::store::StorePaths;
use ezber_core::test_support::store_open;
use ezber_sync::SyncError;
use ezber_sync::config::{
    SyncConfig, sync_config_path, sync_config_read, sync_config_remove, sync_config_write,
};

#[test]
fn settings_are_written_beside_the_store_for_its_owner_only_and_read_back() {
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("data");
    let paths = StorePaths::new(&data);
    let config = SyncConfig::new(
        "https://sync.example.org/",
        "phone",
        " test password: with spaces \n",
    )
    .unwrap();
    assert_eq!(config.server_url, "https://sync.example.org");
    assert_eq!(config.user, "phone");
    assert_eq!(
        config.password, " test password: with spaces ",
        "only the line break at the end goes"
    );
    assert!(
        !format!("{config:?}").contains("test password"),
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
    assert!(
        !log.windows(config.password.len())
            .any(|window| window == config.password.as_bytes())
    );
    assert!(
        std::fs::read_dir(&paths.tmp).unwrap().next().is_none(),
        "nothing left in tmp"
    );
    // Edited by hand: a key nothing reads, a URL no server has, a name no user has, or no password, is refused when read.
    for text in [
        r#"{"server_url": "https://sync.example.org", "user": "phone", "password": "x", "pasword": "x"}"#,
        r#"{"server_url": "ftp://sync.example.org", "user": "phone", "password": "x"}"#,
        r#"{"server_url": "https://sync.example.org", "user": "Phone", "password": "x"}"#,
        r#"{"server_url": "https://sync.example.org", "user": "phone", "password": ""}"#,
        r#"{"server_url": "https://sync.example.org", "user": "phone"}"#,
    ] {
        std::fs::write(sync_config_path(&paths), text).unwrap();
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

#[test]
fn a_user_name_and_a_password_are_checked_when_given() {
    for (user, password) in [
        ("", "x"),
        ("a:b", "x"),
        ("Phone", "x"),
        ("phone", ""),
        ("phone", "\n"),
    ] {
        assert!(
            matches!(
                SyncConfig::new("https://sync.example.org", user, password),
                Err(SyncError::Config { .. })
            ),
            "{user:?} {password:?}"
        );
    }
}

#[test]
fn removing_the_settings_leaves_the_store_and_says_whether_there_were_any() {
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("data");
    let paths = StorePaths::new(&data);
    drop(store_open(&data));
    let config = SyncConfig::new("https://sync.example.org", "phone", "test-password").unwrap();
    sync_config_write(&paths, &config).unwrap();
    assert!(sync_config_remove(&paths).unwrap());
    assert!(!sync_config_path(&paths).exists());
    assert!(paths.log.exists());
    assert!(!sync_config_remove(&paths).unwrap());
}
