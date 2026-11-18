//! The server over HTTPS (`SyncRemote` for `ezber-server`, `protocol`): blocking, with its own TLS and certificate roots (rustls and the Mozilla roots built in), so that it asks nothing of the platform and runs alike on a desktop and on Android.

use std::collections::BTreeSet;
use std::time::Duration;

use ezber_core::store_event::EventWire;
use ezber_core::store_file::{FILE_SNAPSHOT_SIZE_MAX, FileKind};
use serde::de::DeserializeOwned;
use ureq::Agent;
use ureq::http::{Method, Request, Uri};

use crate::protocol::{ProtocolAppended, ProtocolError, ProtocolEvent, ProtocolInfo};
use crate::remote::{RemoteInfo, SyncError, SyncRemote};

/// How long a connection may take to open.
const HTTP_CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
/// How long the server may take to start answering: it checks a snapshot it is sent before it answers.
const HTTP_RESPONSE_TIMEOUT: Duration = Duration::from_secs(120);
/// How long sending or receiving one body may take: the largest file at a slow phone connection's pace. **[guess]**
const HTTP_BODY_TIMEOUT: Duration = Duration::from_secs(30 * 60);
/// The most a response body may hold: the largest file, with room to spare; an event page is far smaller.
const HTTP_RESPONSE_MAX: u64 = 2 * FILE_SNAPSHOT_SIZE_MAX;

/// The hosts a server may be reached at over plain HTTP: this machine only, where nothing travels over a network.
const HTTP_PLAIN_HOSTS: [&str; 3] = ["127.0.0.1", "::1", "localhost"];

/// Checks a server's URL and returns it as the base its paths are put after: `https://` with a host, or `http://` only to this machine, so that a token and private data never cross a network in clear; no user name or password, query or fragment. What is wrong, otherwise.
pub fn server_url_check(url: &str) -> Result<String, String> {
    let uri: Uri = url
        .parse()
        .map_err(|error| format!("{url:?} is not a URL: {error}"))?;
    let scheme = uri
        .scheme_str()
        .ok_or_else(|| format!("{url:?} does not say https://"))?;
    let authority = uri
        .authority()
        .ok_or_else(|| format!("{url:?} names no host"))?;
    if authority.as_str().contains('@') {
        return Err(format!(
            "{url:?} holds a user name; the token goes in the token file"
        ));
    }
    if uri.query().is_some() || url.contains('#') {
        return Err(format!(
            "{url:?} has a query or fragment; give only the server's address"
        ));
    }
    let host = authority
        .host()
        .trim_start_matches('[')
        .trim_end_matches(']');
    match scheme {
        "https" => {}
        "http"
            if HTTP_PLAIN_HOSTS
                .iter()
                .any(|plain| plain.eq_ignore_ascii_case(host)) => {}
        "http" => {
            return Err(format!(
                "{url:?} is plain HTTP to another machine, which would send the token and the reviews in clear; use https://"
            ));
        }
        other => return Err(format!("{url:?} is {other}://, not https://")),
    }
    Ok(format!(
        "{scheme}://{}{}",
        authority.as_str(),
        uri.path().trim_end_matches('/')
    ))
}

/// A server reached over HTTP(S).
pub struct HttpRemote {
    agent: Agent,
    base: String,
    authorization: String,
}

impl HttpRemote {
    /// A client for the server at `server_url` (refused unless `server_url_check` takes it), sending `token` with every request.
    pub fn new(server_url: &str, token: &str) -> Result<HttpRemote, SyncError> {
        let base = server_url_check(server_url).map_err(|detail| SyncError::Config { detail })?;
        let agent: Agent = Agent::config_builder()
            .http_status_as_error(false)
            // A redirect would carry the token elsewhere.
            .max_redirects(0)
            // No proxy from the environment: the server is reached directly, as on a phone.
            .proxy(None)
            .timeout_connect(Some(HTTP_CONNECT_TIMEOUT))
            .timeout_recv_response(Some(HTTP_RESPONSE_TIMEOUT))
            .timeout_send_body(Some(HTTP_BODY_TIMEOUT))
            .timeout_recv_body(Some(HTTP_BODY_TIMEOUT))
            .build()
            .into();
        Ok(HttpRemote {
            agent,
            base,
            authorization: format!("Bearer {token}"),
        })
    }

    /// Sends a request; its status and body, or what went wrong on the way.
    fn call(
        &self,
        method: Method,
        path: &str,
        body: Option<(&str, &[u8])>,
    ) -> Result<(u16, Vec<u8>), SyncError> {
        let request = Request::builder()
            .method(method.clone())
            .uri(format!("{}{path}", self.base))
            .header("Authorization", &self.authorization);
        let request = match body {
            Some((content_type, _)) => request.header("Content-Type", content_type),
            None => request,
        };
        let failed = |error: &dyn std::fmt::Display| SyncError::Remote {
            detail: format!("{method} {path}: {error}"),
        };
        let mut response = match body {
            Some((_, bytes)) => self
                .agent
                .run(request.body(bytes).map_err(|error| failed(&error))?),
            None => self
                .agent
                .run(request.body(()).map_err(|error| failed(&error))?),
        }
        .map_err(|error| failed(&error))?;
        let status = response.status().as_u16();
        let bytes = response
            .body_mut()
            .with_config()
            .limit(HTTP_RESPONSE_MAX)
            .read_to_vec()
            .map_err(|error| failed(&error))?;
        if status == 401 {
            return Err(SyncError::Remote {
                detail: "the server does not accept this device's token (revoked, or mistyped when sync was set up)".to_string(),
            });
        }
        Ok((status, bytes))
    }

    /// A failure the server reported, with what it said.
    fn refused(method: &str, path: &str, status: u16, bytes: &[u8]) -> SyncError {
        let said = serde_json::from_slice::<ProtocolError>(bytes)
            .map(|error| error.error)
            .unwrap_or_else(|_| String::from_utf8_lossy(bytes).chars().take(200).collect());
        let detail = format!("{method} {path}: HTTP {status}: {said}");
        if (400..500).contains(&status) {
            SyncError::Refused { detail }
        } else {
            SyncError::Remote { detail }
        }
    }

    fn json<T: DeserializeOwned>(path: &str, bytes: &[u8]) -> Result<T, SyncError> {
        serde_json::from_slice(bytes).map_err(|error| SyncError::Remote {
            detail: format!("{path}: an answer no server sends: {error}"),
        })
    }

    fn get_json<T: DeserializeOwned>(&self, path: &str) -> Result<T, SyncError> {
        match self.call(Method::GET, path, None)? {
            (200, bytes) => HttpRemote::json(path, &bytes),
            (status, bytes) => Err(HttpRemote::refused("GET", path, status, &bytes)),
        }
    }
}

impl SyncRemote for HttpRemote {
    fn info(&mut self) -> Result<RemoteInfo, SyncError> {
        let info: ProtocolInfo = self.get_json("/v1/info")?;
        Ok(RemoteInfo {
            mailbox_id: info.mailbox_id,
            time_ms: info.time_ms,
            through: info.through,
        })
    }

    fn events_after(
        &mut self,
        after: i64,
        limit: usize,
    ) -> Result<Vec<(i64, EventWire)>, SyncError> {
        let events: Vec<ProtocolEvent> =
            self.get_json(&format!("/v1/events?after={after}&limit={limit}"))?;
        Ok(events
            .into_iter()
            .map(|event| (event.mailbox_number, event.event))
            .collect())
    }

    fn events_append(&mut self, events: &[EventWire]) -> Result<(), SyncError> {
        let body = serde_json::to_vec(events).map_err(|error| SyncError::Core(error.into()))?;
        let path = "/v1/events";
        match self.call(Method::POST, path, Some(("application/json", &body)))? {
            (200, bytes) => HttpRemote::json::<ProtocolAppended>(path, &bytes).map(|_| ()),
            (409, bytes) => Err(SyncError::Conflict {
                event_id: HttpRemote::json::<ProtocolError>(path, &bytes)?
                    .event_id
                    .unwrap_or_default(),
            }),
            (status, bytes) => Err(HttpRemote::refused("POST", path, status, &bytes)),
        }
    }

    fn files_held(&mut self, kind: FileKind) -> Result<BTreeSet<String>, SyncError> {
        let names: Vec<String> = self.get_json(&format!("/v1/files/{}", kind.word()))?;
        Ok(names.into_iter().collect())
    }

    fn file_get(&mut self, kind: FileKind, name: &str) -> Result<Vec<u8>, SyncError> {
        let path = format!("/v1/files/{}/{name}", kind.word());
        match self.call(Method::GET, &path, None)? {
            (200, bytes) => Ok(bytes),
            (404, _) => Err(SyncError::FileAbsent {
                kind,
                name: name.to_string(),
            }),
            (status, bytes) => Err(HttpRemote::refused("GET", &path, status, &bytes)),
        }
    }

    fn file_put(&mut self, kind: FileKind, name: &str, bytes: &[u8]) -> Result<(), SyncError> {
        let path = format!("/v1/files/{}/{name}", kind.word());
        match self.call(
            Method::PUT,
            &path,
            Some(("application/octet-stream", bytes)),
        )? {
            (201 | 204, _) => Ok(()),
            (status, bytes) => Err(HttpRemote::refused("PUT", &path, status, &bytes)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_server_is_reached_over_https_or_over_plain_http_only_on_this_machine() {
        for (url, base) in [
            ("https://sync.example.org", "https://sync.example.org"),
            (
                "https://sync.example.org:8443/ezber/",
                "https://sync.example.org:8443/ezber",
            ),
            ("http://127.0.0.1:8470", "http://127.0.0.1:8470"),
            ("http://localhost:8470/", "http://localhost:8470"),
            ("http://LOCALHOST:8470", "http://LOCALHOST:8470"),
            ("http://[::1]:8470", "http://[::1]:8470"),
        ] {
            assert_eq!(server_url_check(url).as_deref(), Ok(base), "{url}");
            assert!(HttpRemote::new(url, "test-token").is_ok());
        }
        for url in [
            "http://sync.example.org",
            "http://192.168.1.10:8470",
            "http://127.0.0.1.example.org",
            "http://localhost.example.org",
            "http://localhost@example.org",
            "https://user:password@sync.example.org",
            "http://[::2]:8470",
            "ftp://sync.example.org",
            "sync.example.org",
            "https://sync.example.org/?token=x",
            "https://sync.example.org/#x",
            "",
        ] {
            assert!(server_url_check(url).is_err(), "{url}");
            assert!(
                matches!(
                    HttpRemote::new(url, "test-token"),
                    Err(SyncError::Config { .. })
                ),
                "{url}"
            );
        }
    }
}
