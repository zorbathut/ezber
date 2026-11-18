//! A slow or silent client cannot hold the server up: a request head or body that does not arrive in time ends its connection or its request, and connections beyond the cap wait for one to end rather than starving the others.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};

use std::sync::Arc;
use std::sync::atomic::Ordering;

use base64::Engine;
use ezber_server::{
    LoginLimits, ServerLimits, ServerPaths, ServerStats, serve, user_add, user_password,
    user_remove,
};

fn basic(name: &str, password: &str) -> String {
    format!(
        "Basic {}",
        base64::engine::general_purpose::STANDARD.encode(format!("{name}:{password}"))
    )
}

/// A server on a loopback port with `limits`, for the rest of the test process: its address, the `Authorization` header of its one user (`test-user`), its paths and what it counts.
struct Started {
    address: SocketAddr,
    auth: String,
    paths: ServerPaths,
    stats: Arc<ServerStats>,
    _dir: tempfile::TempDir,
}

fn server_start(limits: ServerLimits) -> Started {
    let dir = tempfile::tempdir().unwrap();
    let paths = ServerPaths::new(&dir.path().join("data"));
    user_add(&paths, "test-user", "test-password").unwrap();
    let stats = Arc::new(ServerStats::default());
    let (sender, receiver) = std::sync::mpsc::channel();
    let (served, counted) = (paths.clone(), Arc::clone(&stats));
    std::thread::spawn(move || {
        serve(served, "127.0.0.1:0", limits, counted, move |address| {
            sender.send(address).unwrap()
        })
        .unwrap();
    });
    Started {
        address: receiver.recv().unwrap(),
        auth: basic("test-user", "test-password"),
        paths,
        stats,
        _dir: dir,
    }
}

const SHORT: ServerLimits = ServerLimits {
    connections_max: 2,
    header_timeout: Duration::from_millis(500),
    body_timeout: Duration::from_millis(500),
    connection_timeout: Duration::from_secs(30),
    login: LoginLimits::DEFAULT,
};

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .build()
        .into()
}

fn info_status(started: &Started, auth: &str) -> u16 {
    agent()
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

#[test]
fn a_password_is_verified_once_and_later_requests_with_it_cost_nothing() {
    let started = server_start(ServerLimits::DEFAULT);
    for _ in 0..20 {
        assert_eq!(info_status(&started, &started.auth), 200);
    }
    assert_eq!(
        started.stats.password_verifications.load(Ordering::SeqCst),
        1
    );
    // A wrong password, and a name no user has, cost a verification each, alike.
    assert_eq!(info_status(&started, &basic("test-user", "wrong")), 401);
    assert_eq!(info_status(&started, &basic("nobody", "wrong")), 401);
    assert_eq!(
        started.stats.password_verifications.load(Ordering::SeqCst),
        3
    );
}

#[test]
fn failed_attempts_refuse_a_user_s_credentials_for_a_while_but_not_on_a_device_already_in_use() {
    let limits = ServerLimits {
        login: LoginLimits {
            failures_free: 3,
            lock_first: Duration::from_millis(400),
            lock_max: Duration::from_secs(2),
        },
        ..ServerLimits::DEFAULT
    };
    let started = server_start(limits);
    let count = || started.stats.password_verifications.load(Ordering::SeqCst);
    let guess = || info_status(&started, &basic("test-user", "guess"));
    assert_eq!(info_status(&started, &started.auth), 200, "a device in use");
    for _ in 0..4 {
        assert_eq!(guess(), 401);
    }
    assert_eq!(
        info_status(&started, &started.auth),
        200,
        "the device in use is not locked out"
    );
    // A password right but never verified is refused for now, without hashing.
    user_password(&started.paths, "test-user", "test-password-new").unwrap();
    let new = basic("test-user", "test-password-new");
    let before = count();
    assert_eq!(
        info_status(&started, &new),
        401,
        "refused for now, right as it is"
    );
    assert_eq!(guess(), 401);
    assert_eq!(count(), before, "refused without hashing");
    assert_eq!(
        info_status(&started, &started.auth),
        401,
        "the old password is gone"
    );
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(
        info_status(&started, &new),
        200,
        "taken once the while is over"
    );
    // Failures start again from nothing after a success; a failure after a lock makes the next lock twice as long.
    for _ in 0..4 {
        assert_eq!(guess(), 401);
    }
    std::thread::sleep(Duration::from_millis(450));
    assert_eq!(guess(), 401);
    user_password(&started.paths, "test-user", "test-password-third").unwrap();
    let third = basic("test-user", "test-password-third");
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(
        info_status(&started, &third),
        401,
        "the second lock is longer"
    );
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(info_status(&started, &third), 200);
}

/// A user removed and added again under the same name, by another process while the server runs: the old password is refused, the new one taken.
#[test]
fn a_user_removed_and_added_again_has_only_the_new_password() {
    let started = server_start(ServerLimits::DEFAULT);
    assert_eq!(info_status(&started, &started.auth), 200);
    user_remove(&started.paths, "test-user").unwrap();
    assert_eq!(info_status(&started, &started.auth), 401);
    user_add(&started.paths, "test-user", "test-password-again").unwrap();
    assert_eq!(
        info_status(&started, &started.auth),
        401,
        "the old password is gone"
    );
    assert_eq!(
        info_status(&started, &basic("test-user", "test-password-again")),
        200
    );
    // Added again with the very same password: a new hash, so verified again once.
    let before = started.stats.password_verifications.load(Ordering::SeqCst);
    user_remove(&started.paths, "test-user").unwrap();
    user_add(&started.paths, "test-user", "test-password-again").unwrap();
    assert_eq!(
        info_status(&started, &basic("test-user", "test-password-again")),
        200
    );
    assert_eq!(
        started.stats.password_verifications.load(Ordering::SeqCst),
        before + 1
    );
}
