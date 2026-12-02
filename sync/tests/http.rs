//! The HTTP client over TLS: a server whose certificate no public root vouches for is refused before anything is sent; a proxy's refusal and a silent server are reported as such; a refused sign-in is told apart.

use std::net::TcpListener;
use std::sync::Arc;

use shuhari_sync::SyncError;
use shuhari_sync::http::HttpTransport;
use shuhari_sync::transport::SyncTransport;

#[test]
fn a_server_whose_certificate_no_public_root_signed_is_refused() {
    let certified =
        rcgen::generate_simple_self_signed(vec!["127.0.0.1".to_string(), "localhost".to_string()])
            .unwrap();
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![certified.cert.der().clone()],
            rustls::pki_types::PrivateKeyDer::Pkcs8(certified.signing_key.serialize_der().into()),
        )
        .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let config = Arc::new(config);
    let accepted = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let connection = rustls::ServerConnection::new(config).unwrap();
        let mut tls = rustls::StreamOwned::new(connection, stream);
        let mut buffer = [0u8; 1024];
        // The client gives up during the handshake; what the server reads is whether any request got through.
        std::io::Read::read(&mut tls, &mut buffer).unwrap_or(0)
    });
    let mut remote =
        HttpTransport::new(&format!("https://{address}"), "test-user", "test-secret").unwrap();
    let error = remote.info().unwrap_err();
    assert!(matches!(&error, SyncError::Remote { .. }), "{error:?}");
    assert!(
        error.to_string().to_lowercase().contains("certificate")
            || error.to_string().contains("Issuer"),
        "{error}"
    );
    assert_eq!(accepted.join().unwrap(), 0, "no request reached the server");
}

/// A proxy refusing a request as too large answers with a page of its own: the error says what happened, not the page.
#[test]
fn a_proxy_s_too_large_page_is_reported_as_such() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        use std::io::{BufRead, Read, Write};
        let (stream, _) = listener.accept().unwrap();
        let mut reader = std::io::BufReader::new(stream);
        let mut length = 0;
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                length = value.trim().parse().unwrap();
            }
            if line == "\r\n" {
                break;
            }
        }
        let mut body = vec![0u8; length];
        reader.read_exact(&mut body).unwrap();
        let page = "<html><body>413 Request Entity Too Large</body></html>";
        write!(
            reader.get_mut(),
            "HTTP/1.1 413 Request Entity Too Large\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}",
            page.len()
        )
        .unwrap();
    });
    let mut remote =
        HttpTransport::new(&format!("http://{address}"), "test-user", "test-secret").unwrap();
    let error = remote.records_append("test-mailbox", &[]).unwrap_err();
    let text = error.to_string();
    assert!(matches!(error, SyncError::Refused { .. }), "{error:?}");
    assert!(
        text.contains("too large (HTTP 413)") && !text.contains("<html"),
        "{text}"
    );
}

/// A server that answers every request's head and then sends nothing more.
fn server_stalling() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            std::thread::spawn(move || {
                use std::io::{Read, Write};
                let mut buffer = [0u8; 4096];
                let read = stream.read(&mut buffer).unwrap();
                assert!(read > 0);
                stream
                    .write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 100000\r\n\r\n{\"mailbox_id\"")
                    .unwrap();
                // Held open, silent, until the test process ends.
                std::thread::sleep(std::time::Duration::from_secs(3600));
            });
        }
    });
    format!("http://{address}")
}

#[test]
fn a_call_to_a_server_that_goes_silent_fails_within_its_time() {
    let call = std::time::Duration::from_secs(2);
    let mut remote =
        HttpTransport::with_call_timeout(&server_stalling(), "test-user", "test-secret", call)
            .unwrap();
    let started = std::time::Instant::now();
    let error = remote.info().unwrap_err();
    assert!(matches!(&error, SyncError::Remote { .. }), "{error:?}");
    assert!(started.elapsed() < call * 3, "{:?}", started.elapsed());
}

/// A 401 is the credentials refused, whatever the request, so that a device can ask for the password again.
#[test]
fn a_refused_sign_in_is_told_apart_from_other_failures() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        use std::io::{Read, Write};
        let (mut stream, _) = listener.accept().unwrap();
        let mut buffer = [0u8; 4096];
        assert!(stream.read(&mut buffer).unwrap() > 0);
        let body = r#"{"error":"unauthorized"}"#;
        write!(
            stream,
            "HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
    });
    let mut remote =
        HttpTransport::new(&format!("http://{address}"), "test-user", "test-secret").unwrap();
    assert!(matches!(remote.info(), Err(SyncError::CredentialsRefused)));
}

/// A server answering a JSON request with more than any honest answer holds (a links listing grown without end, say): the client stops reading at its cap for JSON, far below what it takes for a file, and says so.
#[test]
fn a_json_answer_larger_than_any_honest_one_is_refused_unread() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        use std::io::{Read, Write};
        let (mut stream, _) = listener.accept().unwrap();
        let mut buffer = [0u8; 4096];
        assert!(stream.read(&mut buffer).unwrap() > 0);
        let total = shuhari_sync::http::HTTP_JSON_RESPONSE_MAX + (1 << 20);
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {total}\r\n\r\n["
        )
        .unwrap();
        let chunk = vec![b' '; 1 << 20];
        let mut sent = 1;
        // Stops once the client hangs up.
        while sent < total && stream.write_all(&chunk).is_ok() {
            sent += chunk.len() as u64;
        }
    });
    let mut remote =
        HttpTransport::new(&format!("http://{address}"), "test-user", "test-secret").unwrap();
    let error = remote.links().unwrap_err();
    assert!(matches!(&error, SyncError::Remote { .. }), "{error:?}");
}
