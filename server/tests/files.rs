//! Files through the server as devices send them (`EncryptedRemote` over HTTP): a media file two users hold is one blob both read, a snapshot is a blob of each user's own, and a blob read by its id without the key a link holds is ciphertext only.

mod support;

use serde_json::{Value, json};
use shuhari_core::store_file::FileKind;
use shuhari_core::test_support::sha256_hex;
use shuhari_sync::SyncRemote;
use shuhari_sync::crypt::{MasterKey, blob_id};
use support::{Server, base64_encode, bytes_contain, tree};

/// Two users set up with keys of their own: their keys and `Authorization` headers.
fn two_users(server: &Server) -> [(MasterKey, String); 2] {
    ["one", "two"].map(|name| {
        let master = MasterKey::random();
        let auth = server.user_ready_with(name, &master);
        (master, auth)
    })
}

#[test]
fn two_users_sending_the_same_media_file_share_one_blob_and_each_reads_it() {
    let server = Server::start();
    let [(key_one, auth_one), (key_two, auth_two)] = two_users(&server);
    let bytes = b"test media bytes zqx-shared-picture".to_vec();
    let name = sha256_hex(&bytes);
    server
        .remote("one", &key_one)
        .file_put(FileKind::Media, &name, &bytes)
        .unwrap();
    assert_eq!(tree(&server.data().join("blobs")).len(), 1);
    server
        .remote("two", &key_two)
        .file_put(FileKind::Media, &name, &bytes)
        .unwrap();
    let blobs = tree(&server.data().join("blobs"));
    assert_eq!(blobs.len(), 1, "one blob for both");
    for (user, key) in [("one", &key_one), ("two", &key_two)] {
        assert_eq!(
            server
                .remote(user, key)
                .file_get(FileKind::Media, &name)
                .unwrap(),
            bytes,
            "{user}"
        );
    }
    // Each user's link to it is their own, under an id the other's key does not give.
    let links: Vec<Value> = [auth_one, auth_two]
        .iter()
        .map(|auth| server.json("GET", "/v1/links", auth, None).1)
        .collect();
    assert_eq!(
        links
            .iter()
            .map(|links| links.as_array().unwrap().len())
            .collect::<Vec<_>>(),
        [1, 1]
    );
    assert_ne!(links[0][0]["id"], links[1][0]["id"]);
}

#[test]
fn the_same_snapshot_from_two_users_is_a_blob_of_each_s_own() {
    let server = Server::start();
    let [(key_one, _), (key_two, _)] = two_users(&server);
    let bytes = b"test snapshot bytes zqx-snapshot".to_vec();
    let name = sha256_hex(&bytes);
    for (user, key) in [("one", &key_one), ("two", &key_two)] {
        server
            .remote(user, key)
            .file_put(FileKind::Snapshot, &name, &bytes)
            .unwrap();
    }
    assert_eq!(tree(&server.data().join("blobs")).len(), 2);
    for (user, key) in [("one", &key_one), ("two", &key_two)] {
        assert_eq!(
            server
                .remote(user, key)
                .file_get(FileKind::Snapshot, &name)
                .unwrap(),
            bytes,
            "{user}"
        );
    }
}

/// Any user may fetch any blob by its id, and gets only what the device sealed: without the link's key, which lives in the other user's links, it is no use.
#[test]
fn a_blob_fetched_by_its_id_without_its_key_is_ciphertext_only() {
    let server = Server::start();
    let [(key_one, auth_one), (_, auth_two)] = two_users(&server);
    let plaintext = b"test snapshot zqx-private-text-of-user-one, long enough to look for".to_vec();
    server
        .remote("one", &key_one)
        .file_put(FileKind::Snapshot, &sha256_hex(&plaintext), &plaintext)
        .unwrap();
    let [id] = &tree(&server.data().join("blobs"))[..] else {
        panic!("one blob")
    };
    let (status, sealed) = server.request("GET", &format!("/v1/blobs/{id}"), Some(&auth_two), None);
    assert_eq!(status, 200);
    assert_eq!(blob_id(&sealed), *id);
    assert_eq!(sealed.len(), plaintext.len() + 16, "sealed: the tag added");
    assert!(!bytes_contain(&sealed, b"zqx-private-text"));
    assert_eq!(
        server.json("GET", "/v1/links", &auth_two, None).1,
        json!([]),
        "the other user's links are not theirs to read"
    );
    let (_, links) = server.json("GET", "/v1/links", &auth_one, None);
    let link = support::base64_decode(links[0]["record"].as_str().unwrap());
    assert!(
        !bytes_contain(&link, id.as_bytes()) && !bytes_contain(&link, b"snapshot"),
        "the link is sealed too"
    );
    // A link under the other user's id is theirs alone: stored apart, read by no one else.
    let id_one = links[0]["id"].as_str().unwrap();
    assert_eq!(
        server
            .request(
                "PUT",
                &format!("/v1/links/{id_one}"),
                Some(&auth_two),
                Some(b"two's own")
            )
            .0,
        201
    );
    assert_eq!(server.json("GET", "/v1/links", &auth_one, None).1, links);
    assert_eq!(
        server.json("GET", "/v1/links", &auth_two, None).1,
        json!([{"id": id_one, "record": base64_encode(b"two's own")}])
    );
}
