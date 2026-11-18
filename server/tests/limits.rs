//! A slow or silent client cannot hold the server up: a request head or body that does not arrive in time ends its connection or its request, and connections beyond the cap wait for one to end rather than starving the others.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};

use std::sync::Arc;
use std::sync::atomic::Ordering;

use base64::Engine;
use ezber_server::{ServerLimits, ServerPaths, ServerStats, serve, user_add, user_remove};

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

/// A flood of wrong passwords under ever new names: at most `SERVER_VERIFICATIONS_MAX` are hashed at once, each one costing its memory once, and a device already signed in is answered at once all the while.
#[test]
fn password_checks_run_two_at_a_time_and_leave_signed_in_devices_unhindered() {
    let started = server_start(ServerLimits::DEFAULT);
    assert_eq!(info_status(&started, &started.auth), 200);
    let address = started.address;
    let flooding = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let floods: Vec<_> = (0..16)
        .map(|thread| {
            let flooding = std::sync::Arc::clone(&flooding);
            std::thread::spawn(move || {
                let agent = agent();
                let mut tries = 0;
                while flooding.load(Ordering::SeqCst) {
                    let status = agent
                        .get(format!("http://{address}/v1/info"))
                        .header(
                            "Authorization",
                            basic(&format!("guess-{thread}-{tries}"), "wrong-password"),
                        )
                        .call()
                        .unwrap()
                        .status()
                        .as_u16();
                    assert_eq!(status, 401);
                    tries += 1;
                }
                tries
            })
        })
        .collect();
    std::thread::sleep(Duration::from_millis(300));
    let mut slowest = Duration::ZERO;
    for _ in 0..10 {
        let asked = Instant::now();
        assert_eq!(info_status(&started, &started.auth), 200);
        slowest = slowest.max(asked.elapsed());
    }
    flooding.store(false, Ordering::SeqCst);
    let tries: u64 = floods.into_iter().map(|flood| flood.join().unwrap()).sum();
    assert!(tries > 4, "the flood got going: {tries}");
    assert_eq!(
        started
            .stats
            .password_verifications_running_max
            .load(Ordering::SeqCst),
        ezber_server::SERVER_VERIFICATIONS_MAX as u64
    );
    assert!(
        slowest < Duration::from_millis(200),
        "a signed-in device waits on no hash: {slowest:?}"
    );
}

/// What a flood of wrong passwords can get through: the most guesses a second. Run with `--ignored --nocapture`.
#[test]
#[ignore]
fn measure_the_guesses_a_second_a_flood_gets() {
    let started = server_start(ServerLimits::DEFAULT);
    let address = started.address;
    let begun = Instant::now();
    let floods: Vec<_> = (0..32)
        .map(|thread| {
            std::thread::spawn(move || {
                let agent = agent();
                let mut tries = 0;
                while begun.elapsed() < Duration::from_secs(10) {
                    agent
                        .get(format!("http://{address}/v1/info"))
                        .header(
                            "Authorization",
                            basic(&format!("guess-{thread}"), &format!("wrong-{tries}")),
                        )
                        .call()
                        .unwrap();
                    tries += 1;
                }
                tries
            })
        })
        .collect();
    let tries: u64 = floods.into_iter().map(|flood| flood.join().unwrap()).sum();
    let hashed = started.stats.password_verifications.load(Ordering::SeqCst);
    eprintln!(
        "{tries} refused in {:.1} s: {:.1} guesses a second, {hashed} hashed",
        begun.elapsed().as_secs_f64(),
        tries as f64 / begun.elapsed().as_secs_f64()
    );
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

/// A name that is not a user name is refused before it is looked up, hashed or put in any path.
#[test]
fn a_name_that_is_not_a_user_name_is_refused_before_it_is_looked_up() {
    let started = server_start(ServerLimits::DEFAULT);
    for name in [
        "Test-user",
        "..",
        "../test-user",
        &"x".repeat(33),
        "ünï",
        "test user",
        "",
    ] {
        assert_eq!(
            info_status(&started, &basic(name, "test-password")),
            401,
            "{name:?}"
        );
    }
    assert_eq!(started.stats.user_lookups.load(Ordering::SeqCst), 0);
    assert_eq!(
        started.stats.password_verifications.load(Ordering::SeqCst),
        0
    );
    assert_eq!(info_status(&started, &started.auth), 200);
    assert_eq!(started.stats.user_lookups.load(Ordering::SeqCst), 1);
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
