//! The server binary on a loopback port: every route behind the secret its account's state takes, ids and names checked before any path is built, bodies limited, blobs checked against their ids, records numbered in arrival order without a gap and given back exactly as sent, and each user's mailbox and links their own.

mod support;

use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};

use serde_json::{Value, json};
use shuhari_sync::crypt::{MasterKey, blob_id};
use shuhari_sync::protocol::{protocol_secret_hash, protocol_setup_code_canonical};
use support::{
    BINARY, Server, base64_decode, base64_encode, basic, bytes_contain, command, files_at_rest,
    secret_of, tree,
};

/// A record as a device sends it.
fn record(id: &str, bytes: &[u8]) -> Value {
    json!({"event_id": id, "record": base64_encode(bytes)})
}

/// The user `name`'s generation, as `server.db` holds it.
fn generation(data: &Path, name: &str) -> String {
    rusqlite::Connection::open(data.join("server.db"))
        .unwrap()
        .query_row(
            "SELECT generation FROM user WHERE name = ?1",
            [name],
            |row| row.get(0),
        )
        .unwrap()
}

fn setup_body(secret: &str, wrapped: &[u8], check: &[u8; 16]) -> Vec<u8> {
    json!({
        "auth_hash": protocol_secret_hash(secret),
        "wrapped_mk": base64_encode(wrapped),
        "key_check": hex::encode(check),
        "account_salt": hex::encode([0x5a; 16]),
    })
    .to_string()
    .into_bytes()
}

/// Every route, with a body where it takes one: one the route refuses where it can refuse any, so that letting it through changes little.
fn routes() -> Vec<(&'static str, String, Option<Vec<u8>>)> {
    let id = blob_id(b"x");
    vec![
        ("GET", "/v1/account".to_string(), None),
        ("PUT", "/v1/account".to_string(), Some(b"{}".to_vec())),
        ("POST", "/v1/password".to_string(), Some(b"{}".to_vec())),
        ("GET", "/v1/info".to_string(), None),
        ("GET", "/v1/events?after=0".to_string(), None),
        ("POST", "/v1/events".to_string(), Some(b"[]".to_vec())),
        ("POST", "/v1/blobs/held".to_string(), Some(b"[]".to_vec())),
        ("GET", format!("/v1/blobs/{id}"), None),
        ("PUT", format!("/v1/blobs/{id}"), Some(b"not x".to_vec())),
        ("GET", "/v1/links".to_string(), None),
        ("PUT", format!("/v1/links/{id}"), Some(b"x".to_vec())),
    ]
}

/// Every refusal of credentials reads alike: 401, the same body, and the scheme to answer with.
fn assert_unauthorized(
    server: &Server,
    method: &str,
    path: &str,
    auth: Option<&str>,
    body: Option<&[u8]>,
    label: &str,
) {
    let (status, authenticate, bytes) =
        support::request_full(&server.agent, &server.base, method, path, auth, body);
    assert_eq!(status, 401, "{label}: {method} {path}");
    assert_eq!(
        authenticate.as_deref(),
        Some("Basic realm=\"shuhari\""),
        "{label}: {method} {path}"
    );
    assert_eq!(
        serde_json::from_slice::<Value>(&bytes).unwrap(),
        json!({"error": "unauthorized"}),
        "{label}: {method} {path}: nothing more is said"
    );
}

#[test]
fn every_route_refuses_a_request_without_the_secret_its_account_s_state_takes() {
    let mut server = Server::start();
    let phone = server.user_ready("phone");
    let code = server.user_add("desktop");
    let canonical = protocol_setup_code_canonical(&code);
    let refused_everywhere = |server: &Server, auth: Option<&str>, label: &str| {
        for (method, path, body) in routes() {
            assert_unauthorized(server, method, &path, auth, body.as_deref(), label);
        }
    };
    refused_everywhere(&server, None, "no credentials");
    refused_everywhere(&server, Some("Bearer phone"), "not Basic");
    refused_everywhere(&server, Some("Basic !!!"), "not base64");
    refused_everywhere(&server, Some(&basic("phone", "wrong")), "wrong secret");
    refused_everywhere(&server, Some(&basic("nobody", "wrong")), "unknown user");
    refused_everywhere(
        &server,
        Some(&basic("Phone", &secret_of("phone"))),
        "a name in capitals is another name",
    );
    refused_everywhere(
        &server,
        Some(&basic("desktop", &secret_of("phone"))),
        "another user's secret",
    );
    refused_everywhere(
        &server,
        Some(&basic("phone", &canonical)),
        "another user's setup code",
    );
    // An account waiting for its first device takes its setup code for setting it up, and for nothing else.
    let with_code = basic("desktop", &canonical);
    for (method, path, body) in routes() {
        if (method, path.as_str()) == ("PUT", "/v1/account") {
            assert_eq!(
                server
                    .request(method, &path, Some(&with_code), body.as_deref())
                    .0,
                400
            );
        } else {
            assert_unauthorized(
                &server,
                method,
                &path,
                Some(&with_code),
                body.as_deref(),
                "setup code",
            );
        }
    }
    // An account set up takes its `auth` for every route but setting it up.
    for (method, path, body) in routes() {
        if (method, path.as_str()) == ("PUT", "/v1/account") {
            assert_unauthorized(
                &server,
                method,
                &path,
                Some(&phone),
                body.as_deref(),
                "set up already",
            );
        } else {
            let (status, _) = server.request(method, &path, Some(&phone), body.as_deref());
            assert!(status != 401, "{method} {path}: {status}");
        }
    }
    // Removed by another process while the server runs: refused at once; another user is not.
    let output = command(&server.data(), &["user", "remove", "phone"]);
    assert!(output.status.success(), "{output:?}");
    refused_everywhere(&server, Some(&phone), "removed user");
    assert_eq!(
        server
            .request("PUT", "/v1/account", Some(&with_code), Some(b"{}"))
            .0,
        400
    );
    let printed = server.printed_all();
    for secret in [secret_of("phone"), canonical, code, phone] {
        assert!(!printed.contains(&secret), "{printed}");
    }
}

#[test]
fn a_name_that_is_not_a_user_name_is_refused_before_any_path_is_built() {
    let server = Server::start();
    server.user_ready("test-user");
    let before = tree(&server.data());
    for name in [
        "Test-user",
        "..",
        "../test-user",
        &"x".repeat(33),
        "ünï",
        "test user",
        "",
    ] {
        assert_unauthorized(
            &server,
            "GET",
            "/v1/info",
            Some(&basic(name, &secret_of("test-user"))),
            None,
            name,
        );
        assert_unauthorized(
            &server,
            "POST",
            "/v1/events",
            Some(&basic(name, &secret_of("test-user"))),
            Some(b"[]"),
            name,
        );
    }
    assert_eq!(tree(&server.data()), before, "nothing written");
}

#[test]
fn a_setup_code_sets_its_account_up_once_with_what_the_device_sent() {
    let server = Server::start();
    let code = server.user_add("phone");
    let with_code = basic("phone", &protocol_setup_code_canonical(&code));
    let check = [7u8; 16];
    let good = |secret: &str| -> Value {
        serde_json::from_slice(&setup_body(secret, b"test-wrapped", &check)).unwrap()
    };
    let mut refused = Vec::new();
    for (field, value) in [
        ("auth_hash", json!(protocol_secret_hash("x").to_uppercase())),
        ("auth_hash", json!(&protocol_secret_hash("x")[1..])),
        ("auth_hash", json!(7)),
        ("key_check", json!(hex::encode([7u8; 15]))),
        ("key_check", json!(hex::encode([7u8; 17]))),
        ("key_check", json!("zz".repeat(16))),
        ("wrapped_mk", json!("not base64!")),
        ("wrapped_mk", json!("")),
        ("account_salt", json!(hex::encode([5u8; 15]))),
        ("account_salt", json!("ZZ".repeat(16))),
        ("unknown", json!(1)),
    ] {
        let mut body = good("test-secret");
        body[field] = value;
        refused.push(body);
    }
    for body in &refused {
        assert_eq!(
            server.json("PUT", "/v1/account", &with_code, Some(body)).0,
            400,
            "{body}"
        );
    }
    assert_eq!(
        String::from_utf8(command(&server.data(), &["user", "list"]).stdout).unwrap(),
        "phone new\n"
    );
    assert_eq!(
        server.json("PUT", "/v1/account", &with_code, Some(&good("test-secret"))),
        (204, Value::Null)
    );
    assert_eq!(
        String::from_utf8(command(&server.data(), &["user", "list"]).stdout).unwrap(),
        "phone ready\n"
    );
    let auth = basic("phone", "test-secret");
    assert_eq!(
        server.json("GET", "/v1/account", &auth, None),
        (
            200,
            json!({"wrapped_mk": base64_encode(b"test-wrapped"), "key_check": hex::encode(check)})
        )
    );
    assert_eq!(
        server.json("GET", "/v1/info", &auth, None).1["key_check"],
        hex::encode(check)
    );
    // The code is used up: refused like any wrong secret, whatever is sent.
    assert_unauthorized(
        &server,
        "PUT",
        "/v1/account",
        Some(&with_code),
        Some(&setup_body("other", b"other", &check)),
        "code used",
    );
    assert_eq!(
        server.json("GET", "/v1/account", &auth, None).1["wrapped_mk"],
        base64_encode(b"test-wrapped")
    );
    // The data directory holds the secrets' hashes only.
    let canonical = protocol_setup_code_canonical(&code);
    let db = std::fs::read(server.data().join("server.db")).unwrap();
    assert!(
        bytes_contain(&db, protocol_secret_hash("test-secret").as_bytes()),
        "the hash is there to be found"
    );
    for path in files_at_rest(&server.data()) {
        let bytes = std::fs::read(&path).unwrap();
        for secret in [
            code.as_str(),
            canonical.as_str(),
            "test-secret",
            &protocol_secret_hash(&canonical),
        ] {
            assert!(
                !bytes_contain(&bytes, secret.as_bytes()),
                "{} holds {secret}",
                path.display()
            );
        }
    }
}

#[test]
fn a_new_password_s_auth_is_taken_at_once_and_the_old_key_wrapping_is_overwritten() {
    let server = Server::start();
    let code = server.user_add("phone");
    let old_wrapped = b"zqx-old-wrapped-key-under-the-old-password-0123456789";
    let check = [9u8; 16];
    let with_code = basic("phone", &protocol_setup_code_canonical(&code));
    assert_eq!(
        server
            .request(
                "PUT",
                "/v1/account",
                Some(&with_code),
                Some(&setup_body("test-old", old_wrapped, &check))
            )
            .0,
        204
    );
    let old = basic("phone", "test-old");
    for body in [
        json!({"auth_hash": "x", "wrapped_mk": base64_encode(b"new")}),
        json!({"auth_hash": protocol_secret_hash("test-new"), "wrapped_mk": "!"}),
        json!({"auth_hash": protocol_secret_hash("test-new")}),
    ] {
        assert_eq!(
            server.json("POST", "/v1/password", &old, Some(&body)).0,
            400,
            "{body}"
        );
    }
    // A key whose key check is not the account's is refused, and changes nothing.
    let other_key = json!({"auth_hash": protocol_secret_hash("test-new"), "wrapped_mk": base64_encode(b"test-new-wrapped"), "key_check": hex::encode([8u8; 16]), "account_salt": hex::encode([0x5b; 16])});
    assert_eq!(
        server
            .json("POST", "/v1/password", &old, Some(&other_key))
            .0,
        409
    );
    let change = json!({"auth_hash": protocol_secret_hash("test-new"), "wrapped_mk": base64_encode(b"test-new-wrapped"), "key_check": hex::encode(check), "account_salt": hex::encode([0x5b; 16])});
    assert_eq!(
        server.json("POST", "/v1/password", &old, Some(&change)),
        (204, Value::Null)
    );
    assert_unauthorized(&server, "GET", "/v1/info", Some(&old), None, "old auth");
    assert_unauthorized(
        &server,
        "POST",
        "/v1/password",
        Some(&old),
        Some(change.to_string().as_bytes()),
        "old auth",
    );
    let new = basic("phone", "test-new");
    assert_eq!(
        server.json("GET", "/v1/account", &new, None).1,
        json!({"wrapped_mk": base64_encode(b"test-new-wrapped"), "key_check": hex::encode(check)}),
        "the same key check: the same key, wrapped anew"
    );
    // Deleted securely: the key wrapped under the old password is in no file of the server's.
    for path in files_at_rest(&server.data()) {
        assert!(
            !bytes_contain(&std::fs::read(&path).unwrap(), old_wrapped),
            "{}",
            path.display()
        );
    }
}

#[test]
fn each_user_has_a_mailbox_and_links_of_their_own() {
    let server = Server::start();
    let (one, two) = (server.user_ready("one"), server.user_ready("two"));
    server.json(
        "POST",
        "/v1/events",
        &one,
        Some(&json!([record("test-a", b"one's record")])),
    );
    let link = blob_id(b"a link id");
    assert_eq!(
        server
            .request(
                "PUT",
                &format!("/v1/links/{link}"),
                Some(&one),
                Some(b"one's link")
            )
            .0,
        201
    );
    assert_eq!(server.json("GET", "/v1/info", &two, None).1["through"], 0);
    assert_eq!(
        server.json("GET", "/v1/events?after=0", &two, None).1,
        json!([])
    );
    assert_eq!(server.json("GET", "/v1/links", &two, None).1, json!([]));
    // The same ids in another's mailbox and links, with other content: theirs to hold.
    assert_eq!(
        server
            .json(
                "POST",
                "/v1/events",
                &two,
                Some(&json!([record("test-a", b"two's record")]))
            )
            .1,
        json!({"appended": 1})
    );
    assert_eq!(
        server
            .request(
                "PUT",
                &format!("/v1/links/{link}"),
                Some(&two),
                Some(b"two's link")
            )
            .0,
        201
    );
    let (_, one_info) = server.json("GET", "/v1/info", &one, None);
    let (_, two_info) = server.json("GET", "/v1/info", &two, None);
    assert_eq!(
        (one_info["through"].clone(), two_info["through"].clone()),
        (json!(1), json!(1))
    );
    assert_ne!(one_info["mailbox_id"], two_info["mailbox_id"]);
    assert_eq!(
        server.json("GET", "/v1/events?after=0", &one, None).1[0]["record"],
        base64_encode(b"one's record")
    );
    assert_eq!(
        server.json("GET", "/v1/links", &one, None).1,
        json!([{"id": link, "record": base64_encode(b"one's link")}])
    );
    assert_eq!(
        server.json("GET", "/v1/links", &two, None).1,
        json!([{"id": link, "record": base64_encode(b"two's link")}])
    );
}

#[test]
fn blob_and_link_ids_are_checked_before_any_path_is_built() {
    let server = Server::start();
    let auth = server.user_ready("phone");
    let valid = blob_id(b"x");
    let mut ids = vec![
        valid.to_uppercase(),
        valid[1..].to_string(),
        format!("{valid}0"),
        "..%2F..%2Fserver.db".to_string(),
        "..%2Fserver.db".to_string(),
        "../../server.db".to_string(),
        format!("{}%2F..", &valid[3..]),
        "%FF".to_string(),
        "held".to_string(),
    ];
    ids.push(format!("..%2F{}", &valid[3..]));
    let before = tree(&server.data());
    for id in &ids {
        for (method, path) in [
            ("GET", format!("/v1/blobs/{id}")),
            ("PUT", format!("/v1/blobs/{id}")),
            ("PUT", format!("/v1/links/{id}")),
        ] {
            let (status, bytes) = server.request(
                method,
                &path,
                Some(&auth),
                (method == "PUT").then_some(&b"x"[..]),
            );
            assert!(
                status == 400 || status == 404 || status == 405,
                "{method} {path}: {status}"
            );
            assert!(
                !String::from_utf8_lossy(&bytes).contains("SQLite"),
                "{method} {path}"
            );
        }
    }
    for held in [
        json!([valid.to_uppercase()]),
        json!(["../server.db"]),
        json!([valid, "x"]),
    ] {
        assert_eq!(
            server.json("POST", "/v1/blobs/held", &auth, Some(&held)).0,
            400,
            "{held}"
        );
    }
    assert_eq!(tree(&server.data()), before, "nothing written");
}

#[test]
fn blobs_are_taken_only_when_they_hash_to_their_id_and_given_back_as_taken() {
    let server = Server::start();
    let auth = server.user_ready("phone");
    let bytes = b"test sealed bytes of a blob".to_vec();
    let id = blob_id(&bytes);
    let path = format!("/v1/blobs/{id}");
    assert_eq!(server.request("GET", &path, Some(&auth), None).0, 404);
    assert_eq!(
        server
            .json("POST", "/v1/blobs/held", &auth, Some(&json!([id])))
            .1,
        json!([])
    );
    let mut corrupt = bytes.clone();
    corrupt[3] ^= 1;
    for refused in [corrupt, bytes[..bytes.len() / 2].to_vec(), Vec::new()] {
        assert_eq!(
            server.request("PUT", &path, Some(&auth), Some(&refused)).0,
            422
        );
    }
    assert_eq!(
        server.request("PUT", &path, Some(&auth), Some(&bytes)).0,
        201
    );
    assert_eq!(
        server.request("PUT", &path, Some(&auth), Some(&bytes)).0,
        204,
        "held: left as it is"
    );
    assert_eq!(
        server.request("PUT", &path, Some(&auth), Some(b"other")).0,
        204
    );
    assert_eq!(
        server.request("GET", &path, Some(&auth), None),
        (200, bytes.clone())
    );
    // Asked with others, and twice: the held ones, sorted, once.
    let other = blob_id(b"never sent");
    let mut asked = vec![other.clone(), id.clone(), id.clone()];
    asked.sort();
    assert_eq!(
        server
            .json("POST", "/v1/blobs/held", &auth, Some(&json!(asked)))
            .1,
        json!([id])
    );
    let second = b"test second blob".to_vec();
    let second_id = blob_id(&second);
    server.request(
        "PUT",
        &format!("/v1/blobs/{second_id}"),
        Some(&auth),
        Some(&second),
    );
    let mut held = vec![id.clone(), second_id.clone()];
    held.sort();
    assert_eq!(
        server
            .json(
                "POST",
                "/v1/blobs/held",
                &auth,
                Some(&json!([second_id, other, id]))
            )
            .1,
        json!(held)
    );
    assert_eq!(
        std::fs::read(server.data().join("blobs").join(&id)).unwrap(),
        bytes
    );
    assert!(
        tree(&server.data().join("tmp")).is_empty(),
        "nothing left in tmp"
    );
}

#[test]
fn bodies_larger_than_their_limits_are_refused() {
    use shuhari_sync::protocol::{
        PROTOCOL_BLOB_SIZE_MAX, PROTOCOL_EVENTS_BODY_MAX, PROTOCOL_HELD_IDS_MAX,
        PROTOCOL_LINK_SIZE_MAX,
    };
    let server = Server::start();
    let auth = server.user_ready("phone");
    let events = vec![b' '; PROTOCOL_EVENTS_BODY_MAX + 1];
    assert_eq!(
        server
            .request("POST", "/v1/events", Some(&auth), Some(&events))
            .0,
        413
    );
    // The server answers once it has read past the limit, and closes; the body is sent on a thread of its own, whose write fails then, while the answer is read here.
    let address = server.base.strip_prefix("http://").unwrap();
    let mut stream = std::net::TcpStream::connect(address).unwrap();
    use std::io::Write as _;
    write!(
        stream,
        "PUT /v1/blobs/{} HTTP/1.1\r\nHost: x\r\nAuthorization: {auth}\r\nContent-Length: {}\r\n\r\n",
        blob_id(b"large"),
        PROTOCOL_BLOB_SIZE_MAX + 1
    )
    .unwrap();
    let mut writer = stream.try_clone().unwrap();
    let sending = std::thread::spawn(move || {
        let chunk = vec![0u8; 1 << 20];
        let mut left = PROTOCOL_BLOB_SIZE_MAX as usize + 1;
        while left > 0 {
            let size = left.min(chunk.len());
            if writer.write_all(&chunk[..size]).is_err() {
                return;
            }
            left -= size;
        }
    });
    let mut answer = [0u8; 12];
    stream.read_exact(&mut answer).unwrap();
    assert_eq!(&answer, b"HTTP/1.1 413");
    drop(stream);
    sending.join().unwrap();
    let link = vec![0u8; PROTOCOL_LINK_SIZE_MAX + 1];
    assert_eq!(
        server
            .request(
                "PUT",
                &format!("/v1/links/{}", blob_id(b"l")),
                Some(&auth),
                Some(&link)
            )
            .0,
        413
    );
    let link = vec![0u8; PROTOCOL_LINK_SIZE_MAX];
    assert_eq!(
        server
            .request(
                "PUT",
                &format!("/v1/links/{}", blob_id(b"m")),
                Some(&auth),
                Some(&link)
            )
            .0,
        201,
        "at the limit"
    );
    let ids: Vec<String> = (0..=PROTOCOL_HELD_IDS_MAX)
        .map(|n| blob_id(&n.to_le_bytes()))
        .collect();
    assert_eq!(
        server
            .json("POST", "/v1/blobs/held", &auth, Some(&json!(ids)))
            .0,
        400
    );
    assert_eq!(
        server
            .json("POST", "/v1/blobs/held", &auth, Some(&json!(ids[1..])))
            .0,
        200,
        "at the limit"
    );
    let password = vec![b' '; 8192];
    assert_eq!(
        server
            .request("POST", "/v1/password", Some(&auth), Some(&password))
            .0,
        413
    );
    assert_eq!(server.json("GET", "/v1/info", &auth, None).1["through"], 0);
    assert_eq!(
        server
            .json("GET", "/v1/links", &auth, None)
            .1
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn records_come_back_numbered_in_arrival_order_exactly_as_sent_and_held_ids_are_passed_over() {
    let server = Server::start();
    let auth = server.user_ready("phone");
    let odd: Vec<u8> = (0..=255u8).chain([0, 0, 255]).collect();
    let first = vec![record("test-a", b""), record("test-b", &odd)];
    assert_eq!(
        server.json("POST", "/v1/events", &auth, Some(&json!(first))),
        (200, json!({"appended": 2}))
    );
    let (_, got) = server.json("GET", "/v1/events?after=0", &auth, None);
    assert_eq!(
        got,
        json!([
            {"number": 1, "event_id": "test-a", "record": ""},
            {"number": 2, "event_id": "test-b", "record": base64_encode(&odd)},
        ])
    );
    assert_eq!(
        base64_decode(got[1]["record"].as_str().unwrap()),
        odd,
        "byte for byte"
    );
    // Sent again, and again with other bytes: passed over either way, the first bytes kept.
    assert_eq!(
        server
            .json("POST", "/v1/events", &auth, Some(&json!(first)))
            .1,
        json!({"appended": 0})
    );
    let later = vec![
        record("test-b", b"other bytes"),
        record("test-c", b"c"),
        record("test-c", b"c again"),
        record("test-d", b"d"),
    ];
    assert_eq!(
        server
            .json("POST", "/v1/events", &auth, Some(&json!(later)))
            .1,
        json!({"appended": 2})
    );
    let (_, got) = server.json("GET", "/v1/events?after=1&limit=2", &auth, None);
    assert_eq!(
        got,
        json!([
            {"number": 2, "event_id": "test-b", "record": base64_encode(&odd)},
            {"number": 3, "event_id": "test-c", "record": base64_encode(b"c")},
        ])
    );
    let (_, got) = server.json("GET", "/v1/events?after=3", &auth, None);
    assert_eq!(
        got,
        json!([{"number": 4, "event_id": "test-d", "record": base64_encode(b"d")}])
    );
    assert_eq!(server.json("GET", "/v1/info", &auth, None).1["through"], 4);
    // An id no server takes, or a record not base64: refused whole, naming the event, nothing appended and no number given away.
    let long = "x".repeat(129);
    for (bad, record_text) in [
        ("", "eA=="),
        (long.as_str(), "eA=="),
        ("test bad", "eA=="),
        ("test-é", "eA=="),
        ("test-bad", "!"),
    ] {
        let (status, refused) = server.json(
            "POST",
            "/v1/events",
            &auth,
            Some(&json!([record("test-e", b"e"), {"event_id": bad, "record": record_text}])),
        );
        assert_eq!(status, 400, "{bad:?}");
        assert_eq!(refused["event_id"], bad);
    }
    assert_eq!(
        server
            .json(
                "POST",
                "/v1/events",
                &auth,
                Some(&json!([record(&"x".repeat(128), b"longest")]))
            )
            .1,
        json!({"appended": 1})
    );
    assert_eq!(server.json("GET", "/v1/info", &auth, None).1["through"], 5);
    // Not a list of records.
    for body in [
        &b"[{\"event_id\": 1}]"[..],
        b"{}",
        b"[{\"event_id\": \"x\", \"record\": \"\", \"more\": 1}]",
    ] {
        assert_eq!(
            server
                .request("POST", "/v1/events", Some(&auth), Some(body))
                .0,
            400
        );
    }
}

#[test]
fn records_appended_at_once_by_many_devices_are_numbered_without_a_gap_or_a_repeat() {
    let server = std::sync::Arc::new(Server::start());
    let auth = server.user_ready("phone");
    let (threads, batches, size) = (6, 8, 5);
    let appenders: Vec<_> = (0..threads)
        .map(|thread| {
            let (server, auth) = (std::sync::Arc::clone(&server), auth.clone());
            std::thread::spawn(move || {
                for batch in 0..batches {
                    let records: Vec<Value> = (0..size)
                        .map(|n| record(&format!("test-{thread}-{batch}-{n}"), b"r"))
                        .collect();
                    let (status, appended) =
                        server.json("POST", "/v1/events", &auth, Some(&json!(records)));
                    assert_eq!((status, appended), (200, json!({"appended": size})));
                }
            })
        })
        .collect();
    for appender in appenders {
        appender.join().unwrap();
    }
    let total = threads * batches * size;
    let (_, got) = server.json("GET", "/v1/events?after=0", &auth, None);
    let numbers: Vec<i64> = got
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["number"].as_i64().unwrap())
        .collect();
    assert_eq!(numbers, (1..=total as i64).collect::<Vec<_>>());
    let ids: std::collections::BTreeSet<&str> = got
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["event_id"].as_str().unwrap())
        .collect();
    assert_eq!(ids.len(), total);
    // Each batch went in whole, in its order.
    let first: Vec<&str> = got
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["event_id"].as_str().unwrap())
        .filter(|id| id.starts_with("test-0-0-"))
        .collect();
    assert_eq!(
        first,
        (0..size)
            .map(|n| format!("test-0-0-{n}"))
            .collect::<Vec<_>>()
    );
}

#[test]
fn a_page_of_records_is_limited_in_record_bytes() {
    let server = Server::start();
    let auth = server.user_ready("phone");
    // Three records of 5 MiB each: a page gives one at a time, however many are asked for.
    for number in 1..=3u8 {
        let large = vec![number; 5 << 20];
        assert_eq!(
            server
                .json(
                    "POST",
                    "/v1/events",
                    &auth,
                    Some(&json!([record(&format!("test-large-{number}"), &large)]))
                )
                .0,
            200
        );
    }
    for after in 0..3 {
        let (_, got) = server.json(
            "GET",
            &format!("/v1/events?after={after}&limit=1000"),
            &auth,
            None,
        );
        assert_eq!(got.as_array().unwrap().len(), 1, "after {after}");
        assert_eq!(got[0]["number"], after + 1);
    }
    // Small ones fill a page up to the limit of records.
    let small: Vec<Value> = (0..1500)
        .map(|n| record(&format!("test-small-{n}"), b"s"))
        .collect();
    server.json("POST", "/v1/events", &auth, Some(&json!(small)));
    let (_, got) = server.json("GET", "/v1/events?after=3&limit=5000", &auth, None);
    assert_eq!(
        got.as_array().unwrap().len(),
        shuhari_sync::protocol::PROTOCOL_EVENTS_LIMIT_MAX
    );
    let (_, got) = server.json("GET", "/v1/events?after=3&limit=2", &auth, None);
    assert_eq!(got.as_array().unwrap().len(), 2);
}

#[test]
fn the_server_tells_its_time_and_the_account_s_key_check() {
    let server = Server::start();
    let master = MasterKey::random();
    let auth = server.user_ready_with("phone", &master);
    let (_, info) = server.json("GET", "/v1/info", &auth, None);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    assert!((info["time_ms"].as_i64().unwrap() - now).abs() < 60_000);
    assert_eq!(info["through"], 0);
    assert_eq!(info["key_check"], hex::encode(master.keys().check));
    assert_eq!(
        server.json("GET", "/v1/info", &auth, None).1["mailbox_id"],
        info["mailbox_id"],
        "one id for the life of the process"
    );
}

#[test]
fn the_data_directory_is_private_and_served_by_one_server_at_a_time() {
    let server = Server::start();
    server.user_add("phone");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&server.data()), 0o700);
        // One made open to others is closed again.
        std::fs::set_permissions(server.data(), std::fs::Permissions::from_mode(0o755)).unwrap();
        server.user_add("desktop");
        assert_eq!(mode(&server.data()), 0o700);
    }
    let mut second = Command::new(BINARY)
        .args(["serve", "--listen", "127.0.0.1:0", "--data-dir"])
        .arg(server.data())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // A second server that started serving would never end: it is given a while, then stopped and the test failed.
    let waited = std::time::Instant::now();
    let status = loop {
        if let Some(status) = second.try_wait().unwrap() {
            break status;
        }
        if waited.elapsed() > std::time::Duration::from_secs(10) {
            second.kill().unwrap();
            second.wait().unwrap();
            panic!("a second server started on the same data directory");
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    };
    assert!(!status.success());
    let mut said = String::new();
    second
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut said)
        .unwrap();
    assert!(said.contains("another shuhari-server"), "{said}");
    assert_eq!(
        server.request("GET", "/v1/info", Some("x"), None).0,
        401,
        "the first still serves"
    );
}

#[test]
fn every_failure_carries_the_protocol_s_error_body() {
    let server = Server::start();
    let auth = server.user_ready("phone");
    for (method, path, status) in [
        ("GET", "/v1/nothing", 404),
        ("GET", "/", 404),
        ("PATCH", "/v1/info", 405),
        ("DELETE", "/v1/events", 405),
        ("DELETE", &format!("/v1/blobs/{}", blob_id(b"x")), 405),
        ("GET", "/v1/blobs/held", 405),
        ("GET", "/v1/events?after=x", 400),
        ("GET", "/v1/events?unknown=1", 400),
        ("GET", "/v1/blobs/%FF", 400),
        ("GET", &format!("/v1/blobs/{}", blob_id(b"x")), 404),
        ("POST", "/v1/events", 400),
    ] {
        let (got, bytes) = server.request(
            method,
            path,
            Some(&auth),
            (method == "POST").then_some(&b"not json"[..]),
        );
        assert_eq!(got, status, "{method} {path}");
        let body: Value = serde_json::from_slice(&bytes)
            .unwrap_or_else(|_| panic!("{method} {path}: {}", String::from_utf8_lossy(&bytes)));
        assert!(body["error"].is_string(), "{method} {path}: {body}");
    }
}

/// Starting clears the server's own leftovers in `tmp/`, those of a server from before the rename from Ezber among them, and nothing else there.
#[test]
fn a_start_clears_only_the_server_s_own_leftovers_in_tmp() {
    let mut server = Server::start();
    let tmp = server.data().join("tmp");
    std::fs::write(tmp.join("shuhari-server-tmp-left-by-a-crash"), b"x").unwrap();
    std::fs::write(tmp.join("ezber-server-tmp-left-by-a-crash"), b"x").unwrap();
    std::fs::write(tmp.join("someone-else-s"), b"x").unwrap();
    server.restart();
    assert_eq!(tree(&tmp), ["someone-else-s"]);
}

/// Starting removes what a removal or a reset left when it stopped short of deleting it: a user's directory no row names, a generation not the row's.
#[test]
fn a_start_removes_the_data_of_users_and_generations_no_row_names() {
    let mut server = Server::start();
    server.user_ready("phone");
    server.user_add("tablet");
    let current = generation(&server.data(), "phone");
    let users = server.data().join("users");
    let stale = users.join("phone").join("0123456789abcdef0123456789abcdef");
    std::fs::create_dir_all(&stale).unwrap();
    std::fs::write(stale.join("mailbox.db"), b"stale").unwrap();
    std::fs::write(users.join("phone").join("stray"), b"x").unwrap();
    std::fs::create_dir_all(users.join("removed").join("abc")).unwrap();
    std::fs::write(
        users.join("removed").join("abc").join("mailbox.db"),
        b"removed",
    )
    .unwrap();
    std::fs::create_dir_all(users.join("Not A Name")).unwrap();
    std::fs::write(users.join("tablet"), b"a file where a directory goes").unwrap();
    server.restart();
    assert_eq!(tree(&users), [format!("phone/{current}/mailbox.db")]);
    assert_eq!(
        server
            .json(
                "GET",
                "/v1/info",
                &basic("phone", &secret_of("phone")),
                None
            )
            .0,
        200
    );
}

/// Two devices uploading the same blob at once: both succeed, one storing it, the other finding it stored.
#[test]
fn the_same_blob_uploaded_twice_at_once_succeeds_for_both() {
    let server = std::sync::Arc::new(Server::start());
    let auth = server.user_ready("phone");
    for round in 0..5u8 {
        let bytes: Vec<u8> = (0..2_000_000u32).map(|n| (n % 251) as u8 ^ round).collect();
        let path = format!("/v1/blobs/{}", blob_id(&bytes));
        let uploads: Vec<_> = (0..2)
            .map(|_| {
                let (server, auth, path, bytes) = (
                    std::sync::Arc::clone(&server),
                    auth.clone(),
                    path.clone(),
                    bytes.clone(),
                );
                std::thread::spawn(move || {
                    server.request("PUT", &path, Some(&auth), Some(&bytes)).0
                })
            })
            .collect();
        let mut statuses: Vec<u16> = uploads
            .into_iter()
            .map(|upload| upload.join().unwrap())
            .collect();
        statuses.sort();
        assert!(statuses == [201, 204], "{statuses:?}");
    }
}

#[test]
fn what_the_server_writes_is_its_owner_s_alone() {
    let server = Server::start();
    let auth = server.user_ready("phone");
    server.json(
        "POST",
        "/v1/events",
        &auth,
        Some(&json!([record("test-a", b"a")])),
    );
    assert_eq!(
        server
            .request(
                "PUT",
                &format!("/v1/blobs/{}", blob_id(b"a blob")),
                Some(&auth),
                Some(b"a blob")
            )
            .0,
        201
    );
    assert_eq!(
        server
            .request(
                "PUT",
                &format!("/v1/links/{}", blob_id(b"l")),
                Some(&auth),
                Some(b"a link")
            )
            .0,
        201
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut pending = vec![server.data()];
        let mut seen = 0;
        while let Some(path) = pending.pop() {
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode & 0o077, 0, "{} is {mode:o}", path.display());
            seen += 1;
            if path.is_dir() {
                pending.extend(
                    std::fs::read_dir(&path)
                        .unwrap()
                        .map(|entry| entry.unwrap().path()),
                );
            }
        }
        assert!(seen >= 10, "{seen}");
    }
}

/// A data directory from before encryption on the device is refused, saying what to do, and left as it is.
#[test]
fn a_data_directory_of_format_1_is_refused_and_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    std::fs::create_dir_all(&data).unwrap();
    let db = rusqlite::Connection::open(data.join("server.db")).unwrap();
    db.execute_batch(
        "CREATE TABLE meta (key TEXT PRIMARY KEY NOT NULL, value ANY NOT NULL) STRICT;
         CREATE TABLE user (name TEXT PRIMARY KEY NOT NULL, password_phc TEXT NOT NULL, created_ms INTEGER NOT NULL) STRICT;
         INSERT INTO meta VALUES ('format_version', 1);
         INSERT INTO user VALUES ('phone', 'x', 0);",
    )
    .unwrap();
    drop(db);
    let before = std::fs::read(data.join("server.db")).unwrap();
    let serve = Command::new(BINARY)
        .args(["serve", "--listen", "127.0.0.1:0", "--data-dir"])
        .arg(&data)
        .output()
        .unwrap();
    for output in [
        serve,
        command(&data, &["user", "add", "tablet"]),
        command(&data, &["user", "list"]),
    ] {
        assert!(!output.status.success(), "{output:?}");
        let said = String::from_utf8_lossy(&output.stderr);
        assert!(
            said.starts_with("shuhari-server: ")
                && said.contains(&data.display().to_string())
                && !said.contains("panicked"),
            "{said}"
        );
        assert!(output.stdout.is_empty(), "{output:?}");
    }
    assert_eq!(std::fs::read(data.join("server.db")).unwrap(), before);
}

#[test]
fn users_are_added_listed_reset_and_removed_by_name() {
    let server = Server::start();
    let code = server.user_add("phone");
    let output = command(&server.data(), &["user", "add", "phone"]);
    assert!(!output.status.success(), "one user a name");
    for bad in ["Phone", "a b", "a:b", "", &"x".repeat(33), "../x"] {
        let output = command(&server.data(), &["user", "add", bad]);
        assert!(!output.status.success(), "{bad:?}");
        let said = String::from_utf8_lossy(&output.stderr);
        assert!(
            said.starts_with("shuhari-server: ") && !said.contains("panicked"),
            "{said}"
        );
    }
    for verb in ["reset", "remove"] {
        let output = command(&server.data(), &["user", verb, "nobody"]);
        assert!(!output.status.success(), "{verb}");
        assert!(
            String::from_utf8_lossy(&output.stderr).starts_with("shuhari-server: "),
            "{output:?}"
        );
    }
    server.user_ready("desktop");
    server.user_add("b-tablet");
    assert_eq!(
        String::from_utf8(command(&server.data(), &["user", "list"]).stdout).unwrap(),
        "b-tablet new\ndesktop ready\nphone new\n"
    );
    // A reset of an account never set up gives a new code; the old one is refused.
    let reset = support::user_reset(&server.data(), "phone");
    assert_ne!(reset, code);
    assert_unauthorized(
        &server,
        "PUT",
        "/v1/account",
        Some(&basic("phone", &protocol_setup_code_canonical(&code))),
        Some(&setup_body("s", b"w", &[0; 16])),
        "old code",
    );
    assert_eq!(
        server
            .request(
                "PUT",
                "/v1/account",
                Some(&basic("phone", &protocol_setup_code_canonical(&reset))),
                Some(&setup_body("s", b"w", &[0; 16]))
            )
            .0,
        204
    );
    // Each code printed is its own.
    let codes: std::collections::BTreeSet<String> =
        (0..20).map(|n| server.user_add(&format!("u{n}"))).collect();
    assert_eq!(codes.len(), 20);
    let output = command(&server.data(), &["user", "remove", "desktop"]);
    assert!(output.status.success(), "{output:?}");
    assert!(
        !server.data().join("users").join("desktop").exists(),
        "their data deleted"
    );
    assert!(
        !String::from_utf8(command(&server.data(), &["user", "list"]).stdout)
            .unwrap()
            .contains("desktop")
    );
}

#[test]
fn a_user_removed_and_added_again_has_only_the_new_credentials_and_none_of_the_old_data() {
    let server = Server::start();
    let old = server.user_ready("phone");
    server.json(
        "POST",
        "/v1/events",
        &old,
        Some(&json!([record("test-a", b"a")])),
    );
    assert!(
        command(&server.data(), &["user", "remove", "phone"])
            .status
            .success()
    );
    let code = server.user_add("phone");
    assert_unauthorized(&server, "GET", "/v1/info", Some(&old), None, "old auth");
    let new = support::account_setup_raw(
        &server.base,
        "phone",
        &code,
        "test-secret-again",
        &MasterKey::random(),
    );
    assert_eq!(server.json("GET", "/v1/info", &new, None).1["through"], 0);
    // Added again with the very same secret: a new generation, so none of the old data.
    assert!(
        command(&server.data(), &["user", "remove", "phone"])
            .status
            .success()
    );
    let code = server.user_add("phone");
    let same = support::account_setup_raw(
        &server.base,
        "phone",
        &code,
        "test-secret-again",
        &MasterKey::random(),
    );
    assert_eq!(same, new);
    assert_eq!(
        server.json("GET", "/v1/events?after=0", &same, None).1,
        json!([])
    );
}

#[test]
fn a_reset_refuses_the_old_secret_deletes_the_data_and_draws_a_new_mailbox_id() {
    let server = Server::start();
    let auth = server.user_ready("phone");
    server.json(
        "POST",
        "/v1/events",
        &auth,
        Some(&json!([record("test-a", b"a")])),
    );
    let (_, info) = server.json("GET", "/v1/info", &auth, None);
    let old = generation(&server.data(), "phone");
    let old_dir = server.data().join("users/phone").join(&old);
    assert!(old_dir.join("mailbox.db").exists());
    let code = support::user_reset(&server.data(), "phone");
    assert!(!old_dir.exists(), "the data deleted");
    for (method, path, body) in routes() {
        assert_unauthorized(
            &server,
            method,
            &path,
            Some(&auth),
            body.as_deref(),
            "reset",
        );
    }
    assert_eq!(
        tree(&server.data().join("users")),
        Vec::<String>::new(),
        "nothing made for the refused requests"
    );
    // Set up again with the very same secret: a new generation, a new mailbox and a new id for it.
    let again = support::account_setup_raw(
        &server.base,
        "phone",
        &code,
        &secret_of("phone"),
        &MasterKey::random(),
    );
    assert_eq!(again, auth);
    assert_ne!(generation(&server.data(), "phone"), old);
    let (_, renewed) = server.json("GET", "/v1/info", &auth, None);
    assert_eq!(renewed["through"], 0);
    assert_ne!(renewed["mailbox_id"], info["mailbox_id"]);
    assert_ne!(renewed["key_check"], info["key_check"]);
}

/// A request whose credentials were checked before the account was reset and set up again, with the same secret: its body arrives after, and it writes nothing into the new generation's data.
#[test]
fn a_request_checked_before_a_reset_writes_nothing_into_the_account_set_up_again() {
    use std::io::Write as _;
    let server = Server::start();
    let auth = server.user_ready("phone");
    let body = json!([record("test-stale", b"stale")]).to_string();
    let mailbox_id = server.json("GET", "/v1/info", &auth, None).1["mailbox_id"]
        .as_str()
        .unwrap()
        .to_string();
    let address = server.base.strip_prefix("http://").unwrap();
    let mut stream = std::net::TcpStream::connect(address).unwrap();
    write!(
        stream,
        "POST /v1/events?mailbox_id={mailbox_id} HTTP/1.1\r\nHost: x\r\nAuthorization: {auth}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    )
    .unwrap();
    // The head is in: the credentials are checked before the body is read.
    std::thread::sleep(std::time::Duration::from_millis(300));
    let code = support::user_reset(&server.data(), "phone");
    let again = support::account_setup_raw(
        &server.base,
        "phone",
        &code,
        &secret_of("phone"),
        &MasterKey::random(),
    );
    assert_eq!(again, auth, "the same secret, so the same credentials");
    stream.write_all(body.as_bytes()).unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    assert!(answer.starts_with("HTTP/1.1 401"), "{answer}");
    assert_eq!(
        server.json("GET", "/v1/events?after=0", &auth, None).1,
        json!([])
    );
}

/// A ready account whose mailbox is gone though its row is unchanged (lost, or a restore that did not match) is the server's failure, told as such, not a refusal of good credentials; and the mailbox is not made again.
#[test]
fn an_account_whose_data_is_gone_under_an_unchanged_row_is_an_internal_error() {
    let mut server = Server::start();
    server.internal_errors_expected = true;
    let auth = server.user_ready("phone");
    let mailbox_id = server.json("GET", "/v1/info", &auth, None).1["mailbox_id"]
        .as_str()
        .unwrap()
        .to_string();
    let dir = server
        .data()
        .join("users/phone")
        .join(generation(&server.data(), "phone"));
    std::fs::remove_dir_all(&dir).unwrap();
    let append = format!("/v1/events?mailbox_id={mailbox_id}");
    for (method, path, body) in [
        ("GET", "/v1/info", None),
        ("GET", "/v1/events", None),
        ("GET", "/v1/links", None),
        ("POST", append.as_str(), Some(&b"[]"[..])),
    ] {
        assert_eq!(
            server.request(method, path, Some(&auth), body).0,
            500,
            "{method} {path}"
        );
    }
    assert!(!dir.exists());
    let printed = server.printed_all();
    assert!(
        printed.contains("internal error") && printed.contains("mailbox.db"),
        "{printed}"
    );
}

/// A data directory holding users' data whose `server.db` is missing is refused, not given a new one that names no user (after which a start would delete every mailbox as no user's).
#[test]
fn a_data_directory_whose_server_db_is_missing_is_refused_and_its_data_kept() {
    let mut server = Server::start();
    let auth = server.user_ready("phone");
    server.json(
        "POST",
        "/v1/events",
        &auth,
        Some(&json!([record("test-a", b"a")])),
    );
    server.stop();
    let before = tree(&server.data());
    std::fs::rename(
        server.data().join("server.db"),
        server.dir.path().join("server.db.away"),
    )
    .unwrap();
    let serve = Command::new(BINARY)
        .args(["serve", "--listen", "127.0.0.1:0", "--data-dir"])
        .arg(server.data())
        .output()
        .unwrap();
    for output in [serve, command(&server.data(), &["user", "add", "tablet"])] {
        assert!(!output.status.success(), "{output:?}");
        let said = String::from_utf8_lossy(&output.stderr);
        assert!(
            said.starts_with("shuhari-server: ")
                && said.contains("server.db")
                && !said.contains("panicked"),
            "{said}"
        );
    }
    assert!(!server.data().join("server.db").exists());
    std::fs::rename(
        server.dir.path().join("server.db.away"),
        server.data().join("server.db"),
    )
    .unwrap();
    assert_eq!(tree(&server.data()), before, "nothing deleted");
    server.restart();
    assert_eq!(server.json("GET", "/v1/info", &auth, None).1["through"], 1);
}

/// A write names the mailbox it was meant for: one no longer the account's (the server started again since the device read it) is refused whole with 409, one naming none is a request no device sends.
#[test]
fn a_write_naming_another_mailbox_than_the_account_s_is_refused_whole() {
    let mut server = Server::start();
    let auth = server.user_ready("phone");
    let old = server.json("GET", "/v1/info", &auth, None).1["mailbox_id"]
        .as_str()
        .unwrap()
        .to_string();
    server.stop();
    server.restart();
    let records = json!([record("test-a", b"a")]).to_string();
    let link = format!("/v1/links/{}", blob_id(b"a link"));
    for (method, path, body) in [
        (
            "POST",
            format!("/v1/events?mailbox_id={old}"),
            records.as_bytes(),
        ),
        ("PUT", format!("{link}?mailbox_id={old}"), &b"link"[..]),
    ] {
        let (status, bytes) = server.request(method, &path, Some(&auth), Some(body));
        assert_eq!(status, 409, "{path}");
        let error: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(
            error["error"],
            shuhari_sync::protocol::PROTOCOL_MAILBOX_CHANGED
        );
    }
    for (method, path) in [
        ("POST", "/v1/events?"),
        ("PUT", &format!("{link}?") as &str),
    ] {
        assert_eq!(
            server.request(method, path, Some(&auth), Some(b"[]")).0,
            400,
            "{path}"
        );
    }
    assert_eq!(server.json("GET", "/v1/info", &auth, None).1["through"], 0);
    assert_eq!(server.json("GET", "/v1/links", &auth, None).1, json!([]));
}
