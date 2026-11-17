//! A device's sync settings: kept beside the store, readable by their owner only, checked when written and when read.

use ezber_core::store::StorePaths;
use ezber_core::test_support::store_open;
use ezber_sync::SyncError;
use ezber_sync::config::{
    SyncConfig, sync_config_path, sync_config_read, sync_config_write, token_canonical,
};

#[test]
fn settings_are_written_beside_the_store_for_its_owner_only_and_read_back() {
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("data");
    let paths = StorePaths::new(&data);
    let config = SyncConfig::new(
        "https://sync.example.org/",
        "abcd-efgh-ijkl-mnop-qrst-uvwx-yz\n",
    )
    .unwrap();
    assert_eq!(config.server_url, "https://sync.example.org");
    assert_eq!(config.token, "abcdefghijklmnopqrstuvwxyz");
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
        !log.windows(config.token.len())
            .any(|window| window == config.token.as_bytes())
    );
    assert!(
        std::fs::read_dir(&paths.tmp).unwrap().next().is_none(),
        "nothing left in tmp"
    );
    // Edited by hand: a key nothing reads, or plain HTTP to another machine, is refused when read.
    for text in [
        r#"{"server_url": "https://sync.example.org", "token": "abcd", "tokne": "abcd"}"#,
        r#"{"server_url": "http://sync.example.org", "token": "abcd"}"#,
        r#"{"server_url": "https://sync.example.org", "token": "not a token!"}"#,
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
fn a_token_is_its_letters_and_digits_however_it_was_typed() {
    assert_eq!(token_canonical(" ABCD-efgh\n").as_deref(), Some("abcdefgh"));
    for text in ["", " - \n", "abc1", "abc!"] {
        assert_eq!(token_canonical(text), None, "{text:?}");
    }
}
