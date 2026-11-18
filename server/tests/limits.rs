//! A slow or silent client cannot hold the server up: a request head or body that does not arrive in time ends its connection or its request, and connections beyond the cap wait for one to end rather than starving the others.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};

use ezber_server::{ServerLimits, ServerPaths, serve, token_add};

/// A server on a loopback port with `limits`, for the rest of the test process; its address and a token.
fn server_start(limits: ServerLimits) -> (SocketAddr, String, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let paths = ServerPaths::new(&dir.path().join("data"));
    let token = token_add(&paths, "test-device").unwrap();
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        serve(paths, "127.0.0.1:0", limits, move |address| {
            sender.send(address).unwrap()
        })
        .unwrap();
    });
    (receiver.recv().unwrap(), token, dir)
}

const SHORT: ServerLimits = ServerLimits {
    connections_max: 2,
    header_timeout: Duration::from_millis(500),
    body_timeout: Duration::from_millis(500),
    connection_timeout: Duration::from_secs(30),
};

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
    let (address, _token, _dir) = server_start(SHORT);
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
    let (address, token, _dir) = server_start(SHORT);
    let mut stream = TcpStream::connect(address).unwrap();
    write!(
        stream,
        "POST /v1/events HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer {token}\r\nContent-Length: 100\r\nConnection: close\r\n\r\n[{{"
    )
    .unwrap();
    let got = String::from_utf8(read_to_close(&mut stream)).unwrap();
    assert!(got.starts_with("HTTP/1.1 408"), "{got}");
}

#[test]
fn connections_beyond_the_cap_wait_for_one_to_end() {
    let (address, token, _dir) = server_start(SHORT);
    // As many silent connections as the cap allows.
    let silent: Vec<TcpStream> = (0..SHORT.connections_max)
        .map(|_| TcpStream::connect(address).unwrap())
        .collect();
    std::thread::sleep(Duration::from_millis(100));
    let started = Instant::now();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .build()
        .into();
    let response = agent
        .get(format!("http://{address}/v1/info"))
        .header("Authorization", format!("Bearer {token}"))
        .call()
        .unwrap();
    let waited = started.elapsed();
    assert_eq!(response.status().as_u16(), 200);
    assert!(
        waited >= Duration::from_millis(300),
        "served only once a silent connection timed out: {waited:?}"
    );
    drop(silent);
}
