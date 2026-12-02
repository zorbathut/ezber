//! The server as a round uses it, sealed and opened with the account's key (`shuhari_sync::encrypted::EncryptedRemote`), over a server in memory that sees only what is sealed.

mod support;

use sha2::{Digest, Sha256};
use shuhari_core::store_event::EventWire;
use shuhari_core::store_file::FileKind;
use shuhari_sync::crypt::MasterKey;
use shuhari_sync::encrypted::EncryptedRemote;
use shuhari_sync::protocol::PROTOCOL_EVENTS_BODY_MAX;
use shuhari_sync::{SyncError, SyncRemote};
use support::{Faults, MemoryServer, TransportFaulty, remote};

fn event(id: &str, payload: &str) -> EventWire {
    EventWire {
        number: 1,
        event_id: id.to_string(),
        device_id: "test-device".to_string(),
        format_version: 1,
        time_ms: 1_900_000_000_000,
        utc_offset_minutes: 60,
        kind: "test-kind".to_string(),
        payload: payload.to_string(),
    }
}

fn media_name(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

#[test]
fn an_event_comes_back_exactly_as_sent_its_payload_text_byte_for_byte() {
    let mut server = MemoryServer::new("test-mailbox", 0);
    let sent = vec![
        event("test-duplicate-keys", r#"{"a":1,"a":2}"#),
        event("test-whitespace", " \n {\"a\" :\t1 }  "),
        event("test-escapes", r#"{"s":"é\n\"\\ 😀 é"}"#),
        event("test-long", &format!("{{\"x\":\"{}\"}}", "y".repeat(5000))),
    ];
    remote(&mut server, &Faults::default())
        .events_append(&sent)
        .unwrap();
    // Each record is padded to whole blocks and holds nothing in clear but its event id.
    for (_, record) in &server.records {
        assert_eq!((record.sealed.len() - 24 - 16) % 256, 0);
        assert!(!record.sealed.windows(4).any(|window| window == b"test"));
    }
    let page = remote(&mut server, &Faults::default())
        .events_after(0, 100)
        .unwrap();
    assert!(page.skipped.is_empty());
    assert_eq!(page.through, 4);
    let got: Vec<EventWire> = page.events.into_iter().map(|(_, event)| event).collect();
    assert_eq!(got, sent);
}

#[test]
fn an_event_id_held_is_passed_over_whatever_its_record_holds() {
    let mut server = MemoryServer::new("test-mailbox", 0);
    let mut remote = remote(&mut server, &Faults::default());
    remote
        .events_append(&[event("test-one", r#"{"v":1}"#)])
        .unwrap();
    remote
        .events_append(&[event("test-one", r#"{"v":2}"#), event("test-two", "{}")])
        .unwrap();
    let page = remote.events_after(0, 100).unwrap();
    assert_eq!(page.events.len(), 2);
    assert_eq!(page.events[0].1.payload, r#"{"v":1}"#);
}

#[test]
fn events_go_in_pages_within_the_server_s_body_limit_and_one_too_large_is_refused_by_name() {
    let mut server = MemoryServer::new("test-mailbox", 0);
    let large = format!("{{\"x\":\"{}\"}}", "y".repeat(9 << 20));
    let events: Vec<EventWire> = (0..4)
        .map(|i| event(&format!("test-large-{i}"), &large))
        .collect();
    remote(&mut server, &Faults::default())
        .events_append(&events)
        .unwrap();
    assert_eq!(server.count(), 4);
    assert!(
        server.append_bodies.len() >= 2,
        "{:?}",
        server.append_bodies
    );
    assert!(
        server
            .append_bodies
            .iter()
            .all(|body| *body <= PROTOCOL_EVENTS_BODY_MAX)
    );
    let too_large = format!("{{\"x\":\"{}\"}}", "y".repeat(PROTOCOL_EVENTS_BODY_MAX));
    let error = remote(&mut server, &Faults::default())
        .events_append(&[
            event("test-small", "{}"),
            event("test-too-large", &too_large),
        ])
        .unwrap_err();
    assert!(
        matches!(&error, SyncError::Refused { detail } if detail.contains("test-too-large")),
        "{error}"
    );
}

#[test]
fn a_device_whose_key_is_not_the_account_s_refuses_before_anything_is_sent() {
    let mut server = MemoryServer::new("test-mailbox", 0);
    let mut other = EncryptedRemote::new(
        TransportFaulty {
            server: &mut server,
            faults: Faults::default(),
        },
        &MasterKey::from_bytes([9; 32]),
    );
    assert!(matches!(other.info(), Err(SyncError::KeyMismatch)));
    assert!(remote(&mut server, &Faults::default()).info().is_ok());
}

#[test]
fn a_file_put_by_another_device_after_the_links_were_read_is_found_by_reading_them_again() {
    let mut server = MemoryServer::new("test-mailbox", 0);
    let bytes = b"test media sent later".to_vec();
    let name = media_name(&bytes);
    let mut server_b = server.clone();
    {
        // Device A lists the links: none.
        let mut a = remote(&mut server, &Faults::default());
        assert!(a.files_held(FileKind::Media).unwrap().is_empty());
        // Meanwhile device B sends the file (here into a copy, merged below, as the borrow allows).
        remote(&mut server_b, &Faults::default())
            .file_put(FileKind::Media, &name, &bytes)
            .unwrap();
        a.transport().server.blobs = server_b.blobs.clone();
        a.transport().server.links = server_b.links.clone();
        assert_eq!(a.file_get(FileKind::Media, &name).unwrap(), bytes);
        // A file no device sent reads as absent.
        assert!(matches!(
            a.file_get(FileKind::Media, &"0".repeat(64)),
            Err(SyncError::FileAbsent { .. })
        ));
    }
}

#[test]
fn a_server_giving_another_blob_s_bytes_is_caught_and_a_missing_blob_reads_as_absent() {
    let mut server = MemoryServer::new("test-mailbox", 0);
    let (one, two) = (b"test media one".to_vec(), b"test media two".to_vec());
    let mut device = remote(&mut server, &Faults::default());
    device
        .file_put(FileKind::Media, &media_name(&one), &one)
        .unwrap();
    device
        .file_put(FileKind::Media, &media_name(&two), &two)
        .unwrap();
    drop(device);
    let ids: Vec<String> = server.blobs.keys().cloned().collect();
    let swapped = server.blobs[&ids[1]].clone();
    server.blobs.insert(ids[0].clone(), swapped);
    let mut device = remote(&mut server, &Faults::default());
    let mut errors = 0;
    for bytes in [&one, &two] {
        match device.file_get(FileKind::Media, &media_name(bytes)) {
            Ok(got) => assert_eq!(&got, bytes),
            Err(SyncError::Remote { detail }) => {
                assert!(detail.contains("does not open"), "{detail}");
                errors += 1;
            }
            Err(other) => panic!("{other}"),
        }
    }
    assert_eq!(errors, 1);
    drop(device);
    server.blobs.clear();
    let mut device = remote(&mut server, &Faults::default());
    assert!(device.files_held(FileKind::Media).unwrap().is_empty());
    assert!(matches!(
        device.file_get(FileKind::Media, &media_name(&one)),
        Err(SyncError::FileAbsent { .. })
    ));
}

#[test]
fn media_seal_alike_for_every_account_and_other_files_per_account() {
    let bytes = b"test file bytes".to_vec();
    let name = media_name(&bytes);
    let blobs = |key: [u8; 32], kind: FileKind| {
        let mut server = MemoryServer::new("test-mailbox", 0);
        server.key_check = MasterKey::from_bytes(key).keys().check.to_vec();
        EncryptedRemote::new(
            TransportFaulty {
                server: &mut server,
                faults: Faults::default(),
            },
            &MasterKey::from_bytes(key),
        )
        .file_put(kind, &name, &bytes)
        .unwrap();
        (server.blobs, server.links)
    };
    let (media_one, links_one) = blobs([1; 32], FileKind::Media);
    let (media_two, links_two) = blobs([2; 32], FileKind::Media);
    assert_eq!(media_one, media_two, "one blob for the same picture");
    assert_ne!(
        links_one.keys().collect::<Vec<_>>(),
        links_two.keys().collect::<Vec<_>>(),
        "links named per account"
    );
    let (manifest_one, _) = blobs([1; 32], FileKind::Manifest);
    let (manifest_two, _) = blobs([2; 32], FileKind::Manifest);
    assert_ne!(
        manifest_one.keys().collect::<Vec<_>>(),
        manifest_two.keys().collect::<Vec<_>>()
    );
    assert_eq!(
        manifest_one,
        blobs([1; 32], FileKind::Manifest).0,
        "the same on each of the account's devices"
    );
    // A blob fetched without its key is ciphertext only.
    let blob = media_one.values().next().unwrap();
    assert!(
        !blob
            .windows(bytes.len())
            .any(|window| window == bytes.as_slice())
    );
}

/// The mailbox changed between the round's `info` and its writes (the server started again, or the account was set up again): the records and links are refused whole, as meant for a mailbox that is no longer the account's, and nothing is written.
#[test]
fn writes_meant_for_a_mailbox_no_longer_the_account_s_are_refused_whole() {
    let mut server = MemoryServer::new("test-mailbox", 0);
    let mut device = remote(&mut server, &Faults::default());
    device.info().unwrap();
    device.transport().server.mailbox_id = "test-mailbox-after-a-start".to_string();
    assert!(matches!(
        device.events_append(&[event("test-one", "{}")]),
        Err(SyncError::MailboxChanged)
    ));
    let bytes = b"test media".to_vec();
    assert!(matches!(
        device.file_put(FileKind::Media, &media_name(&bytes), &bytes),
        Err(SyncError::MailboxChanged)
    ));
    drop(device);
    assert_eq!((server.count(), server.links.len()), (0, 0));
}

/// Every record is sealed under a nonce of its own, drawn at random: the same event sealed twice, for two servers, gives two records that share no nonce and no ciphertext.
#[test]
fn the_same_event_sealed_twice_shares_neither_nonce_nor_ciphertext() {
    let (mut one, mut two) = (
        MemoryServer::new("test-mailbox", 0),
        MemoryServer::new("test-mailbox", 0),
    );
    let events = [event("test-one", "{}"), event("test-two", "{}")];
    remote(&mut one, &Faults::default())
        .events_append(&events)
        .unwrap();
    remote(&mut two, &Faults::default())
        .events_append(&events)
        .unwrap();
    let nonces: std::collections::BTreeSet<Vec<u8>> = one
        .records
        .iter()
        .chain(&two.records)
        .map(|(_, record)| record.sealed[..24].to_vec())
        .collect();
    assert_eq!(nonces.len(), 4, "four records, four nonces");
    for ((_, a), (_, b)) in one.records.iter().zip(&two.records) {
        assert_ne!(a.sealed[24..], b.sealed[24..]);
    }
}

/// A page holding a gap in the numbers (a record the server withholds): only the numbers the server gave are passed over, and the gap reaches the merge, which refuses it.
#[test]
fn a_gap_in_a_page_is_not_passed_over_as_records_skipped() {
    let mut server = MemoryServer::new("test-mailbox", 0);
    remote(&mut server, &Faults::default())
        .events_append(&[
            event("test-one", "{}"),
            event("test-two", "{}"),
            event("test-three", "{}"),
        ])
        .unwrap();
    server.records[2].1.sealed[30] ^= 1;
    server.records.remove(1);
    let page = remote(&mut server, &Faults::default())
        .events_after(0, 100)
        .unwrap();
    assert_eq!(page.events.iter().map(|(n, _)| *n).collect::<Vec<_>>(), [1]);
    assert_eq!(
        page.skipped.iter().map(|(n, _)| *n).collect::<Vec<_>>(),
        [3]
    );
    assert_eq!(page.through, 3);
}

/// A link is the file's whose kind and name give its id: one sealed under another link's id fails to open (the associated data binds it), and one sealed under the right associated data but naming another file is passed over, so that a server cannot make one file read as another.
#[test]
fn a_link_naming_another_file_than_its_id_says_is_passed_over() {
    let mut server = MemoryServer::new("test-mailbox", 0);
    let (one, two) = (b"test media one".to_vec(), b"test media two".to_vec());
    let mut device = remote(&mut server, &Faults::default());
    device
        .file_put(FileKind::Media, &media_name(&one), &one)
        .unwrap();
    device
        .file_put(FileKind::Media, &media_name(&two), &two)
        .unwrap();
    drop(device);
    let keys = support::key_test().keys();
    let id_one = shuhari_sync::crypt::link_id(&keys.index, "media", &media_name(&one));
    let id_two = shuhari_sync::crypt::link_id(&keys.index, "media", &media_name(&two));
    // Swapped between ids: neither opens.
    let mut swapped = server.clone();
    let (a, b) = (
        swapped.links[&id_one].clone(),
        swapped.links[&id_two].clone(),
    );
    swapped.links.insert(id_one.clone(), b);
    swapped.links.insert(id_two.clone(), a);
    assert!(
        remote(&mut swapped, &Faults::default())
            .files_held(FileKind::Media)
            .unwrap()
            .is_empty()
    );
    // Sealed under the first's id, naming a third file the account never sent, with the first's blob and key.
    let other = media_name(b"test media never sent");
    let first = remote(&mut server, &Faults::default())
        .file_get(FileKind::Media, &media_name(&one))
        .unwrap();
    assert_eq!(first, one);
    let opened = shuhari_sync::crypt::record_open(
        &keys.record,
        &shuhari_sync::crypt::link_associated(&id_one),
        &server.links[&id_one],
    )
    .unwrap();
    let mut plain: serde_json::Value = serde_json::from_slice(&opened).unwrap();
    plain["name"] = serde_json::json!(other);
    let resealed = shuhari_sync::crypt::record_seal(
        &keys.record,
        &shuhari_sync::crypt::link_associated(&id_one),
        &serde_json::to_vec(&plain).unwrap(),
    );
    server.links.insert(id_one, resealed);
    let held = remote(&mut server, &Faults::default())
        .files_held(FileKind::Media)
        .unwrap();
    assert_eq!(held, std::collections::BTreeSet::from([media_name(&two)]));
}
