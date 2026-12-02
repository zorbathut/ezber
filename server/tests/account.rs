//! An account's life as devices live it, against the server binary: set up once by the first device with the setup code, joined by the others with the password, the password changed, and the account reset under running devices. Each join stretches the password, so each device joins once per test.

mod support;

use serde_json::json;
use shuhari_core::event::EventRevealButton;
use shuhari_core::history::Grade;
use shuhari_core::session::{Session, SessionNext};
use shuhari_core::store::AnkiImportReplace;
use shuhari_core::test_support::{
    AnkiFixture, FIXTURE_DECK_TURKISH, SESSION_START_MS, SessionScene, SyncDevice,
};
use shuhari_sync::account::{AccountJoined, account_join, account_password_change};
use shuhari_sync::config::SyncConfig;
use shuhari_sync::crypt::{MasterKey, password_keys};
use shuhari_sync::http::HttpTransport;
use shuhari_sync::protocol::{
    ProtocolAccountSetup, protocol_secret_hash, protocol_setup_code_canonical,
};
use shuhari_sync::{SyncError, SyncRemote, SyncRound, sync_round};
use support::{PASSWORD, Server, base64_encode, basic, command};

const HOUR_MS: i64 = 3_600_000;

fn review(session: &mut Session) {
    let SessionNext::Presented(_) = session.review_next().unwrap() else {
        panic!("a card is up")
    };
    session.review_shown(1).unwrap();
    session
        .review_reveal(EventRevealButton::Show, 2, vec![])
        .unwrap();
    session
        .review_grade(Grade::Good, false, 3, 4, vec![])
        .unwrap();
}

/// A scene and a first device that imported the review deck and reviewed a card, and a second, new.
fn devices() -> (SessionScene, SyncDevice, SyncDevice) {
    let scene = SessionScene::with_fixture(&AnkiFixture::review_deck());
    let mut a = SyncDevice::open(&scene.scene.data, SESSION_START_MS, 7);
    a.session
        .anki_import(&scene.scene.collection, AnkiImportReplace::IfNoDeckImport)
        .unwrap();
    a.session.deck_handover(FIXTURE_DECK_TURKISH).unwrap();
    a.session.model_load_frozen(&scene.frozen).unwrap();
    review(&mut a.session);
    let b = SyncDevice::open(
        &scene.scene.root.path().join("b"),
        SESSION_START_MS + HOUR_MS,
        8,
    );
    (scene, a, b)
}

fn round(config: &SyncConfig, device: &mut SyncDevice) -> Result<SyncRound, SyncError> {
    sync_round(&mut config.remote().unwrap(), &mut device.session)
}

/// Rounds on each device in turn, enough for every event to reach every device.
fn settle(devices: &mut [(&SyncConfig, &mut SyncDevice)]) {
    for _ in 0..3 {
        for (config, device) in devices.iter_mut() {
            let round = round(config, device).unwrap();
            assert_eq!((round.skipped_unreadable, round.skipped_newer), (0, 0));
        }
    }
}

fn ids(device: &mut SyncDevice) -> Vec<String> {
    let mut ids = device.fold_ids();
    ids.sort();
    ids
}

/// What the account's mailbox holds now: how many records.
fn through(config: &SyncConfig) -> i64 {
    config.remote().unwrap().info().unwrap().through
}

fn join(
    server: &Server,
    password: &str,
    code: Option<&str>,
) -> Result<(SyncConfig, AccountJoined), SyncError> {
    account_join(&server.base, "owner", password, code)
}

fn user_list(server: &Server) -> String {
    String::from_utf8(command(&server.data(), &["user", "list"]).stdout).unwrap()
}

#[test]
fn the_first_device_sets_the_account_up_with_the_code_and_the_others_sign_in_with_the_password() {
    let server = Server::start();
    let code = server.user_add("owner");
    // A wrong code: neither set up nor signed in.
    let wrong = "aaaa-aaaa-aaaa-aaaa-aaaa-aaaa-aa";
    assert!(matches!(
        join(&server, PASSWORD, Some(wrong)),
        Err(SyncError::Config { .. })
    ));
    assert_eq!(user_list(&server), "owner new\n");
    let (first, joined) = join(&server, PASSWORD, Some(&code.to_uppercase())).unwrap();
    assert_eq!(
        joined,
        AccountJoined::SetUp,
        "the code as typed in capitals is the same code"
    );
    assert_eq!(user_list(&server), "owner ready\n");
    // The code is used up: refused on its own, and a device given it with the password signs in.
    let (status, _) = server.request(
        "PUT",
        "/v1/account",
        Some(&basic("owner", &protocol_setup_code_canonical(&code))),
        Some(json!({"auth_hash": protocol_secret_hash("x"), "wrapped_mk": "eA==", "key_check": "00".repeat(16)}).to_string().as_bytes()),
    );
    assert_eq!(status, 401);
    let (again, joined) = join(&server, PASSWORD, Some(&code)).unwrap();
    assert_eq!(joined, AccountJoined::SignedInCodeRefused);
    assert_eq!(
        *again.master_key, *first.master_key,
        "the account's one key"
    );
    let (signed_in, joined) = join(&server, PASSWORD, None).unwrap();
    assert_eq!(joined, AccountJoined::SignedIn);
    assert_eq!(
        (signed_in.auth.as_str(), signed_in.master_key.as_str()),
        (first.auth.as_str(), first.master_key.as_str())
    );
    // A wrong password signs in to nothing, with the code or without.
    for code in [None, Some(code.as_str())] {
        assert!(
            matches!(
                join(&server, "test-a-wrong-password", code),
                Err(SyncError::Config { .. })
            ),
            "{code:?}"
        );
    }
    assert_eq!(through(&first), 0);
}

#[test]
fn two_devices_racing_to_set_up_the_account_end_with_its_one_key() {
    let server = std::sync::Arc::new(Server::start());
    let race = |name: &'static str, passwords: [&'static str; 2]| {
        let code = server.user_add(name);
        let joins: Vec<_> = passwords
            .into_iter()
            .map(|password| {
                let (server, code) = (std::sync::Arc::clone(&server), code.clone());
                std::thread::spawn(move || account_join(&server.base, name, password, Some(&code)))
            })
            .collect();
        joins
            .into_iter()
            .map(|join| join.join().unwrap())
            .collect::<Vec<_>>()
    };
    // With the same password, one sets it up and the other signs in to the same key.
    let mut joined = race("owner", [PASSWORD, PASSWORD]);
    joined.sort_by_key(|result| {
        result
            .as_ref()
            .map(|(_, joined)| *joined as u8)
            .unwrap_or(9)
    });
    let [
        Ok((set_up, AccountJoined::SetUp)),
        Ok((signed_in, AccountJoined::SignedInCodeRefused)),
    ] = &joined[..]
    else {
        panic!("{joined:?}")
    };
    assert_eq!(*set_up.master_key, *signed_in.master_key);
    // With different passwords, one sets it up and the other is refused.
    let joined = race("other", [PASSWORD, "test-another-password-entirely"]);
    let set_up: Vec<_> = joined
        .iter()
        .filter(|result| matches!(result, Ok((_, AccountJoined::SetUp))))
        .collect();
    let refused: Vec<_> = joined
        .iter()
        .filter(|result| matches!(result, Err(SyncError::Config { .. })))
        .collect();
    assert_eq!((set_up.len(), refused.len()), (1, 1), "{joined:?}");
}

/// The first device's setup reached the server but its answer was lost: trying again with the same code and password signs it in to the key it made.
#[test]
fn a_setup_whose_answer_was_lost_is_found_done_by_the_retry() {
    let server = Server::start();
    let code = server.user_add("owner");
    let account_salt = [0x5a; 16];
    let keys = password_keys("owner", &account_salt, PASSWORD);
    let master = MasterKey::random();
    let setup = ProtocolAccountSetup {
        auth_hash: protocol_secret_hash(&keys.auth_text()),
        wrapped_mk: base64_encode(&master.wrap(&keys.kek, "owner", &account_salt)),
        key_check: hex::encode(master.keys().check),
        account_salt: hex::encode(account_salt),
    };
    let transport =
        HttpTransport::new(&server.base, "owner", &protocol_setup_code_canonical(&code)).unwrap();
    assert!(transport.account_setup(&setup).unwrap());
    let (config, joined) = join(&server, PASSWORD, Some(&code)).unwrap();
    assert_eq!(joined, AccountJoined::SignedInCodeRefused);
    assert_eq!(config.master_key.as_str(), hex::encode(master.bytes()));
}

#[test]
fn a_new_password_refuses_the_old_at_once_and_keeps_the_account_s_key_and_data() {
    let (_scene, mut a, mut b) = devices();
    let server = Server::start();
    let code = server.user_add("owner");
    let (config_a, _) = join(&server, PASSWORD, Some(&code)).unwrap();
    let (old_b, _) = join(&server, PASSWORD, None).unwrap();
    settle(&mut [(&config_a, &mut a), (&old_b, &mut b)]);
    let held = ids(&mut a);
    let new_a = account_password_change(&config_a, "test-the-new-password-chosen").unwrap();
    assert_eq!(
        *new_a.master_key, *config_a.master_key,
        "the same key, wrapped anew"
    );
    assert_ne!(*new_a.auth, *config_a.auth);
    let (status, _) = server.request(
        "GET",
        "/v1/info",
        Some(&basic("owner", &config_a.auth)),
        None,
    );
    assert_eq!(status, 401, "the old auth refused at once");
    assert!(matches!(
        round(&old_b, &mut b),
        Err(SyncError::CredentialsRefused)
    ));
    assert!(
        matches!(join(&server, PASSWORD, None), Err(SyncError::Config { .. })),
        "the old password signs in to nothing"
    );
    // The other device given the new password reads everything sent before.
    review(&mut a.session);
    round(&new_a, &mut a).unwrap();
    let (new_b, joined) = join(&server, "test-the-new-password-chosen", None).unwrap();
    assert_eq!(joined, AccountJoined::SignedIn);
    assert_eq!(*new_b.master_key, *config_a.master_key);
    settle(&mut [(&new_a, &mut a), (&new_b, &mut b)]);
    assert_eq!(ids(&mut b), ids(&mut a));
    assert!(held.iter().all(|id| ids(&mut b).contains(id)));
}

/// The account reset by the operator while its devices use it: they are refused; the first to join again sets it up with a new salt and key, so that old settings sign in to nothing even when the password is the same again; and everything comes back from the devices.
#[test]
fn a_reset_under_running_devices_starts_the_account_again_with_a_new_key_and_loses_nothing() {
    let (scene, mut a, mut b) = devices();
    let mut c = SyncDevice::open(
        &scene.scene.root.path().join("c"),
        SESSION_START_MS + 2 * HOUR_MS,
        9,
    );
    let server = Server::start();
    let code = server.user_add("owner");
    let (old_a, _) = join(&server, PASSWORD, Some(&code)).unwrap();
    let (old_b, _) = join(&server, PASSWORD, None).unwrap();
    let old_c = old_b.clone();
    settle(&mut [(&old_a, &mut a), (&old_b, &mut b), (&old_c, &mut c)]);
    let events = ids(&mut a);
    let users = server.data().join("users").join("owner");
    let old_generation = std::fs::read_dir(&users)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let code = support::user_reset(&server.data(), "owner");
    assert!(!old_generation.exists(), "the old data deleted");
    for (config, device) in [(&old_a, &mut a), (&old_b, &mut b)] {
        assert!(matches!(
            round(config, device),
            Err(SyncError::CredentialsRefused)
        ));
    }
    let stale =
        json!([{"event_id": "test-stale-request", "record": base64_encode(b"stale")}]).to_string();
    assert_eq!(
        server
            .request(
                "POST",
                "/v1/events",
                Some(&basic("owner", &old_a.auth)),
                Some(stale.as_bytes())
            )
            .0,
        401
    );
    // Set up again by the first device, with the same password: a new account salt, so a new auth, and a new key.
    let (new_a, joined) = join(&server, PASSWORD, Some(&code)).unwrap();
    assert_eq!(joined, AccountJoined::SetUp);
    assert_ne!(*new_a.auth, *old_a.auth);
    assert_ne!(*new_a.master_key, *old_a.master_key);
    // Whoever holds only an old device's settings (a thief) is refused: no round, no record under an event id it knows, no password change.
    review(&mut c.session);
    assert!(matches!(
        round(&old_c, &mut c),
        Err(SyncError::CredentialsRefused)
    ));
    let c_before = ids(&mut c);
    let known = events.first().unwrap();
    let junk = json!([{"event_id": known, "record": base64_encode(&[0u8; 296])}]).to_string();
    assert_eq!(
        server
            .request(
                "POST",
                "/v1/events",
                Some(&basic("owner", &old_c.auth)),
                Some(junk.as_bytes())
            )
            .0,
        401
    );
    assert!(matches!(
        account_password_change(&old_c, "test-password-stale-key"),
        Err(SyncError::CredentialsRefused)
    ));
    assert_eq!(through(&new_a), 0, "nothing sent under the old key");
    // A device holding a key that is not the account's, signed in all the same (a server's mistake), cannot wrap it over the account's: the server compares its key check.
    let stale_change = shuhari_sync::protocol::ProtocolPasswordChange {
        auth_hash: shuhari_sync::protocol::protocol_secret_hash("test-auth-stale"),
        wrapped_mk: "AAAA".repeat(18),
        key_check: hex::encode(old_c.master_key().keys().check),
        account_salt: hex::encode([0x5b; 16]),
    };
    let refused = HttpTransport::new(&server.base, "owner", &new_a.auth)
        .unwrap()
        .password_change(&stale_change)
        .unwrap_err();
    assert!(
        matches!(refused, SyncError::Refused { ref detail } if detail.contains("409")),
        "{refused}"
    );
    assert!(
        join(&server, PASSWORD, None).is_ok(),
        "the account's key is still the one set up"
    );
    let (new_b, _) = join(&server, PASSWORD, None).unwrap();
    assert_eq!(*new_b.master_key, *new_a.master_key);
    let (new_c, _) = join(&server, PASSWORD, None).unwrap();
    settle(&mut [(&new_a, &mut a), (&new_b, &mut b), (&new_c, &mut c)]);
    let mut all = std::collections::BTreeSet::new();
    for device in [&mut a, &mut b, &mut c] {
        let held = ids(device);
        assert!(
            events.iter().all(|id| held.contains(id)),
            "every device holds every event of before the reset"
        );
        all.extend(held);
    }
    let mut remote = new_b.remote().unwrap();
    let mut held = Vec::new();
    let mut after = 0;
    loop {
        let page = remote.events_after(after, 1000).unwrap();
        if page.is_empty() {
            break;
        }
        assert!(
            page.skipped.is_empty(),
            "every record opens under the new key"
        );
        after = page.through;
        held.extend(page.events.into_iter().map(|(_, event)| event.event_id));
    }
    // A merge's marker made in the last round goes at the next, so the devices may hold one or two the mailbox does not yet.
    assert!(
        events.iter().all(|id| held.contains(id)),
        "every event sent before the reset is in the new mailbox"
    );
    assert!(
        c_before.iter().all(|id| held.contains(id)),
        "and what the device stopped for its old key made meanwhile"
    );
    assert!(
        held.iter().all(|id| all.contains(id)),
        "and nothing else: nothing of the stale request"
    );
}

/// The same user name and password on two servers give two `auth`s: neither operator holds a sign-in to the other.
#[test]
fn the_same_name_and_password_on_two_servers_sign_in_apart() {
    let (one, two) = (Server::start(), Server::start());
    let (code_one, code_two) = (one.user_add("owner"), two.user_add("owner"));
    let (config_one, _) = join(&one, PASSWORD, Some(&code_one)).unwrap();
    let (config_two, _) = join(&two, PASSWORD, Some(&code_two)).unwrap();
    assert_ne!(*config_one.auth, *config_two.auth);
    assert_eq!(
        one.request(
            "GET",
            "/v1/info",
            Some(&basic("owner", &config_two.auth)),
            None
        )
        .0,
        401
    );
}

/// A salt is given to anyone, before signing in: for an account set up, its own; for a name with no account, or one waiting for its first device, a stand-in, the same at every asking and shaped as a real one.
#[test]
fn salts_are_given_alike_for_names_with_and_without_an_account() {
    let server = Server::start();
    let code = server.user_add("owner");
    server.user_add("waiting");
    let salt = |name: &str| {
        let (status, body) = server.json("GET", &format!("/v1/salt?user={name}"), "", None);
        assert_eq!(status, 200, "{name}");
        body["account_salt"].as_str().unwrap().to_string()
    };
    let before = salt("owner");
    join(&server, PASSWORD, Some(&code)).unwrap();
    let after = salt("owner");
    assert_ne!(before, after, "the account's own once set up");
    for name in ["nobody", "waiting", "owner"] {
        let first = salt(name);
        assert_eq!(first, salt(name), "{name}: stable");
        assert!(
            first.len() == 32
                && first
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()),
            "{first}"
        );
    }
    assert_ne!(salt("nobody"), salt("waiting"));
}

/// A server handing a device the account's key as it was wrapped before the account was set up again (with today's salt) is refused by the device: the wrapping is bound to the salt.
#[test]
fn a_key_wrapped_under_another_account_salt_is_refused() {
    let server = Server::start();
    let code = server.user_add("owner");
    join(&server, PASSWORD, Some(&code)).unwrap();
    let db = rusqlite::Connection::open(server.data().join("server.db")).unwrap();
    let old: Vec<u8> = db
        .query_row(
            "SELECT wrapped_mk FROM user WHERE name = 'owner'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let code = support::user_reset(&server.data(), "owner");
    join(&server, PASSWORD, Some(&code)).unwrap();
    db.execute(
        "UPDATE user SET wrapped_mk = ?1 WHERE name = 'owner'",
        [&old],
    )
    .unwrap();
    let error = join(&server, PASSWORD, None).unwrap_err();
    assert!(
        matches!(&error, SyncError::Remote { detail } if detail.contains("does not open")),
        "{error}"
    );
}

/// A server giving a key check that does not match the wrapped key it gives (or the reverse) is refused by the device signing in.
#[test]
fn a_key_check_not_the_wrapped_key_s_is_refused() {
    let server = Server::start();
    let code = server.user_add("owner");
    join(&server, PASSWORD, Some(&code)).unwrap();
    let db = rusqlite::Connection::open(server.data().join("server.db")).unwrap();
    db.execute(
        "UPDATE user SET key_check = ?1 WHERE name = 'owner'",
        [&[3u8; 16][..]],
    )
    .unwrap();
    let error = join(&server, PASSWORD, None).unwrap_err();
    assert!(
        matches!(&error, SyncError::Remote { detail } if detail.contains("key check")),
        "{error}"
    );
}

/// Several devices making their first exchange at once, thousands of records each, while the operator adds a user: every append goes through, numbered without a gap, and nothing waits past its turn into an error.
#[test]
fn first_exchanges_at_once_and_a_user_added_meanwhile_all_go_through() {
    let server = Server::start();
    let code = server.user_add("owner");
    let (config, _) = join(&server, PASSWORD, Some(&code)).unwrap();
    let payload = format!("{{\"x\":\"{}\"}}", "y".repeat(600));
    std::thread::scope(|scope| {
        let senders: Vec<_> = (0..3)
            .map(|device| {
                let (config, payload) = (&config, &payload);
                scope.spawn(move || {
                    let events: Vec<shuhari_core::store_event::EventWire> = (0..5000)
                        .map(|n| shuhari_core::store_event::EventWire {
                            number: n + 1,
                            event_id: format!("test-{device}-{n}"),
                            device_id: format!("test-device-{device}"),
                            format_version: 1,
                            time_ms: 0,
                            utc_offset_minutes: 0,
                            kind: "test-kind".to_string(),
                            payload: payload.clone(),
                        })
                        .collect();
                    let mut remote = config.remote().unwrap();
                    remote.info().unwrap();
                    remote.events_append(&events).unwrap();
                })
            })
            .collect();
        for n in 0..5 {
            server.user_add(&format!("added-{n}"));
        }
        for sender in senders {
            sender.join().unwrap();
        }
    });
    assert_eq!(through(&config), 15_000);
}
