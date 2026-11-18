//! The HTTP client over TLS: a server whose certificate no public root vouches for is refused before anything is sent.

use std::net::TcpListener;
use std::sync::Arc;

use ezber_sync::http::HttpRemote;
use ezber_sync::{SyncError, SyncRemote};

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
        HttpRemote::new(&format!("https://{address}"), "test-user", "test-password").unwrap();
    let error = remote.info().unwrap_err();
    assert!(matches!(&error, SyncError::Remote { .. }), "{error:?}");
    assert!(
        error.to_string().to_lowercase().contains("certificate")
            || error.to_string().contains("Issuer"),
        "{error}"
    );
    assert_eq!(accepted.join().unwrap(), 0, "no request reached the server");
}
