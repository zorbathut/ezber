//! A slow or silent client cannot hold the server up: a request head or body that does not arrive in time ends its connection or its request, and connections beyond the cap wait for one to end rather than starving the others.

mod support;

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};

use shuhari_server::{ServerLimits, ServerPaths, serve, user_add};
use shuhari_sync::crypt::MasterKey;

/// A server on a loopback port with `limits`, for the rest of the test process: its address and the `Authorization` header of its one user (`test-user`), set up.
struct Started {
    address: SocketAddr,
    auth: String,
    _dir: tempfile::TempDir,
}

fn server_start(limits: ServerLimits) -> Started {
    let dir = tempfile::tempdir().unwrap();
    let paths = ServerPaths::new(&dir.path().join("data"));
    let code = user_add(&paths, "test-user").unwrap();
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        serve(paths, "127.0.0.1:0", limits, move |address| {
            sender.send(address).unwrap()
        })
        .unwrap();
    });
    let address = receiver.recv().unwrap();
    let auth = support::account_setup_raw(
        &format!("http://{address}"),
        "test-user",
        &code,
        "test-secret",
        &MasterKey::random(),
    );
    Started {
        address,
        auth,
        _dir: dir,
    }
}

const SHORT: ServerLimits = ServerLimits {
    connections_max: 2,
    header_timeout: Duration::from_millis(500),
    body_timeout: Duration::from_millis(500),
    connection_timeout: Duration::from_secs(30),
    links_max: ServerLimits::DEFAULT.links_max,
};

fn info_status(started: &Started, auth: &str) -> u16 {
    support::agent()
        .get(format!("http://{}/v1/info", started.address))
        .header("Authorization", auth)
        .call()
        .unwrap()
        .status()
        .as_u16()
}

/// Reads until the server closes the connection; what it sent.
fn read_to_close(stream: &mut TcpStream) -> Vec<u8> {
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let mut got = Vec::new();
    stream
        .read_to_end(&mut got)
        .expect("closed by the server before the test's own timeout");
    got
}

#[test]
fn a_request_head_that_does_not_arrive_in_time_ends_the_connection() {
    let started = server_start(SHORT);
    let address = started.address;
    for sent in [&b""[..], b"GET /v1/info HTTP/1.1\r\nHost: x\r\n"] {
        let mut stream = TcpStream::connect(address).unwrap();
        stream.write_all(sent).unwrap();
        let started = Instant::now();
        read_to_close(&mut stream);
        let waited = started.elapsed();
        assert!(waited >= Duration::from_millis(400), "{waited:?}");
        assert!(waited < Duration::from_secs(5), "{waited:?}");
    }
}

#[test]
fn a_request_body_that_does_not_arrive_in_time_is_refused() {
    let started = server_start(SHORT);
    let (address, auth) = (started.address, started.auth.clone());
    let mut stream = TcpStream::connect(address).unwrap();
    write!(
        stream,
        "POST /v1/events HTTP/1.1\r\nHost: x\r\nAuthorization: {auth}\r\nContent-Length: 100\r\nConnection: close\r\n\r\n[{{"
    )
    .unwrap();
    let got = String::from_utf8(read_to_close(&mut stream)).unwrap();
    assert!(got.starts_with("HTTP/1.1 408"), "{got}");
}

#[test]
fn connections_beyond_the_cap_wait_for_one_to_end() {
    let served = server_start(SHORT);
    let (address, auth) = (served.address, served.auth.clone());
    // As many silent connections as the cap allows.
    let silent: Vec<TcpStream> = (0..SHORT.connections_max)
        .map(|_| TcpStream::connect(address).unwrap())
        .collect();
    std::thread::sleep(Duration::from_millis(100));
    let started = Instant::now();
    let status = info_status(&served, &auth);
    let waited = started.elapsed();
    assert_eq!(status, 200);
    assert!(
        waited >= Duration::from_millis(300),
        "served only once a silent connection timed out: {waited:?}"
    );
    drop(silent);
}

/// A connection lasting longer than its whole allowance is ended, whatever it is doing.
#[test]
fn a_connection_is_ended_after_its_whole_allowance() {
    let started = server_start(ServerLimits {
        connection_timeout: Duration::from_millis(600),
        header_timeout: Duration::from_secs(10),
        body_timeout: Duration::from_secs(10),
        ..SHORT
    });
    let mut stream = TcpStream::connect(started.address).unwrap();
    write!(
        stream,
        "POST /v1/events HTTP/1.1\r\nHost: x\r\nAuthorization: {}\r\nContent-Length: 100\r\n\r\n",
        started.auth
    )
    .unwrap();
    // A body trickling in, never in time for the whole allowance.
    let begun = Instant::now();
    stream
        .set_read_timeout(Some(Duration::from_millis(100)))
        .unwrap();
    let mut closed = false;
    while begun.elapsed() < Duration::from_secs(5) {
        if stream.write_all(b" ").is_err() {
            closed = true;
            break;
        }
        let mut buffer = [0u8; 64];
        match stream.read(&mut buffer) {
            Ok(0) => {
                closed = true;
                break;
            }
            Ok(_) => panic!("an answer came before the body was done"),
            Err(error)
                if error.kind() == std::io::ErrorKind::WouldBlock
                    || error.kind() == std::io::ErrorKind::TimedOut => {}
            Err(_) => {
                closed = true;
                break;
            }
        }
    }
    let lasted = begun.elapsed();
    assert!(closed, "still open after {lasted:?}");
    assert!(
        lasted >= Duration::from_millis(500) && lasted < Duration::from_secs(3),
        "{lasted:?}"
    );
}

/// The scheme's name is taken in any case, as HTTP has it.
#[test]
fn the_basic_scheme_is_taken_in_any_case() {
    let started = server_start(ServerLimits::DEFAULT);
    let encoded = started.auth.strip_prefix("Basic ").unwrap().to_string();
    for scheme in ["basic", "BASIC", "bAsIc"] {
        assert_eq!(
            info_status(&started, &format!("{scheme} {encoded}")),
            200,
            "{scheme}"
        );
    }
    assert_eq!(info_status(&started, &format!("Bearer {encoded}")), 401);
}

/// A user's links are held to `ServerLimits::links_max`: one more is refused, saying why, and one put again in place of one held is taken.
#[test]
fn links_beyond_the_most_a_user_may_hold_are_refused() {
    let started = server_start(ServerLimits {
        links_max: 3,
        ..ServerLimits::DEFAULT
    });
    let base = format!("http://{}", started.address);
    let auth = started.auth.clone();
    let agent = support::agent();
    let put = |n: u8| {
        let path = format!("/v1/links/{}", shuhari_sync::crypt::blob_id(&[n]));
        support::request_full(&agent, &base, "PUT", &path, Some(&auth), Some(b"link")).0
    };
    assert_eq!([put(1), put(2), put(3)], [201, 201, 201]);
    assert_eq!(put(4), 422);
    assert_eq!(put(2), 204, "replacing one held adds none");
}
