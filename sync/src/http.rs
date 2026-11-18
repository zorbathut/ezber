//! The server over HTTPS (`SyncRemote` for `ezber-server`, `protocol`): blocking, with its own TLS and certificate roots (rustls and the Mozilla roots built in), so that it asks nothing of the platform and runs alike on a desktop and on Android. Plain HTTP is taken too, and a round over it to another machine warns (`SyncWarning::Unencrypted`).

use std::collections::BTreeSet;
use std::time::Duration;

use base64::Engine;
use ezber_core::store_event::EventWire;
use ezber_core::store_file::{FILE_SNAPSHOT_SIZE_MAX, FileKind};
use serde::de::DeserializeOwned;
use ureq::Agent;
use ureq::http::{Method, Request, Uri};

use crate::protocol::{ProtocolAppended, ProtocolError, ProtocolEvent, ProtocolInfo};
use crate::remote::{RemoteInfo, RemotePage, SyncError, SyncRemote};

/// How long one call that sends or receives JSON (all but a file) may take in all, from connecting to the last byte of its answer: the largest page of events at a slow connection's pace, so that a server or a network that goes silent fails the round rather than holding it. **[guess]**
pub const HTTP_CALL_TIMEOUT: Duration = Duration::from_secs(120);
/// How long a connection may take to open.
const HTTP_CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
/// How long the server may take to start answering: it checks a snapshot it is sent before it answers.
const HTTP_RESPONSE_TIMEOUT: Duration = Duration::from_secs(120);
/// How long sending or receiving one file may take: the largest file at a slow phone connection's pace. **[guess]** The HTTP library has no limit on a pause within a body, so a transfer that stalls holds its round until this runs out.
const HTTP_BODY_TIMEOUT: Duration = Duration::from_secs(30 * 60);
/// The most a response body may hold: the largest file, with room to spare; an event page is far smaller.
const HTTP_RESPONSE_MAX: u64 = 2 * FILE_SNAPSHOT_SIZE_MAX;

/// Whether `host` (as a URL names it, an IPv6 address without its brackets) is this machine, where nothing travels over a network.
fn host_is_loopback(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|address| address.is_loopback())
}

/// A server's URL checked (`server_url_check`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerUrl {
    /// The base the protocol's paths are put after: scheme, host, port and any path, without a trailing `/`.
    pub base: String,
    /// Plain HTTP to another machine: the password and the data cross a network in clear, unless something on the way (a VPN, say) protects them.
    pub unencrypted: bool,
}

/// A URL as it may be shown: anything before an `@` after the scheme (a user name and password typed into it) left out, so that a refusal never repeats a password.
fn url_shown(url: &str) -> String {
    let start = url.find("://").map_or(0, |scheme| scheme + 3);
    match url[start..].rfind('@') {
        Some(at) => format!("{}…@{}", &url[..start], &url[start + at + 1..]),
        None => url.to_string(),
    }
}

/// Checks a server's URL: `https://`, or `http://` (taken, but `unencrypted` unless the host is this machine), with a host; no user name or password, query or fragment. What is wrong, otherwise.
pub fn server_url_check(url: &str) -> Result<ServerUrl, String> {
    let shown = url_shown(url);
    let uri: Uri = url
        .parse()
        .map_err(|error| format!("{shown:?} is not a URL: {error}"))?;
    let scheme = uri
        .scheme_str()
        .ok_or_else(|| format!("{shown:?} does not say https://"))?;
    let authority = uri
        .authority()
        .ok_or_else(|| format!("{shown:?} names no host"))?;
    if authority.as_str().contains('@') {
        return Err(format!(
            "{shown:?} holds a user name or password; give them apart from the URL"
        ));
    }
    if uri.query().is_some() || url.contains('#') {
        return Err(format!(
            "{shown:?} has a query or fragment; give only the server's address"
        ));
    }
    let host = authority
        .host()
        .trim_start_matches('[')
        .trim_end_matches(']');
    let unencrypted = match scheme {
        "https" => false,
        "http" => !host_is_loopback(host),
        other => return Err(format!("{shown:?} is {other}://, not https://")),
    };
    Ok(ServerUrl {
        base: format!(
            "{scheme}://{}{}",
            authority.as_str(),
            uri.path().trim_end_matches('/')
        ),
        unencrypted,
    })
}

/// A server reached over HTTP(S).
pub struct HttpRemote {
    /// For the calls that move JSON, each held to `HTTP_CALL_TIMEOUT` in all.
    agent_json: Agent,
    /// For files, each body held to `HTTP_BODY_TIMEOUT`.
    agent_files: Agent,
    url: ServerUrl,
    authorization: String,
}

impl HttpRemote {
    /// A client for the server at `server_url` (refused unless `server_url_check` takes it), sending the user's name and password (HTTP Basic) with every request.
    pub fn new(server_url: &str, user: &str, password: &str) -> Result<HttpRemote, SyncError> {
        HttpRemote::with_call_timeout(server_url, user, password, HTTP_CALL_TIMEOUT)
    }

    /// `new` with each JSON call held to `call` in all: a test seam, so that a test sees a silent server fail in seconds.
    #[doc(hidden)]
    pub fn with_call_timeout(
        server_url: &str,
        user: &str,
        password: &str,
        call: Duration,
    ) -> Result<HttpRemote, SyncError> {
        let url = server_url_check(server_url).map_err(|detail| SyncError::Config { detail })?;
        let config = || {
            Agent::config_builder()
                .http_status_as_error(false)
                // A redirect would carry the password elsewhere.
                .max_redirects(0)
                // No proxy from the environment: the server is reached directly, as on a phone.
                .proxy(None)
                .timeout_connect(Some(HTTP_CONNECT_TIMEOUT))
                .timeout_recv_response(Some(HTTP_RESPONSE_TIMEOUT))
        };
        Ok(HttpRemote {
            agent_json: config().timeout_global(Some(call)).build().into(),
            agent_files: config()
                .timeout_send_body(Some(HTTP_BODY_TIMEOUT))
                .timeout_recv_body(Some(HTTP_BODY_TIMEOUT))
                .build()
                .into(),
            url,
            authorization: format!(
                "Basic {}",
                base64::engine::general_purpose::STANDARD.encode(format!("{user}:{password}"))
            ),
        })
    }

    /// Sends a request; its status and body, or what went wrong on the way.
    fn call(
        &self,
        agent: &Agent,
        method: Method,
        path: &str,
        body: Option<(&str, &[u8])>,
    ) -> Result<(u16, Vec<u8>), SyncError> {
        let request = Request::builder()
            .method(method.clone())
            .uri(format!("{}{path}", self.url.base))
            .header("Authorization", &self.authorization);
        let request = match body {
            Some((content_type, _)) => request.header("Content-Type", content_type),
            None => request,
        };
        let failed = |error: &dyn std::fmt::Display| SyncError::Remote {
            detail: format!("{method} {path}: {error}"),
        };
        let mut response = match body {
            Some((_, bytes)) => agent.run(request.body(bytes).map_err(|error| failed(&error))?),
            None => agent.run(request.body(()).map_err(|error| failed(&error))?),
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
                detail: "the server did not accept the user name and password (wrong, changed, or the user removed)".to_string(),
            });
        }
        Ok((status, bytes))
    }

    /// A failure the server reported, with what it said.
    fn refused(method: &str, path: &str, status: u16, bytes: &[u8]) -> SyncError {
        let detail = match serde_json::from_slice::<ProtocolError>(bytes) {
            Ok(error) => format!("{method} {path}: HTTP {status}: {}", error.error),
            // Not the server's own answer: a proxy in front of it, whose page is no use to show.
            Err(_) if status == 413 => format!(
                "{method} {path}: the server or a proxy in front of it refused the request as too large (HTTP 413)"
            ),
            Err(_) => {
                format!("{method} {path}: HTTP {status} from the server or a proxy in front of it")
            }
        };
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
        match self.call(&self.agent_json, Method::GET, path, None)? {
            (200, bytes) => HttpRemote::json(path, &bytes),
            (status, bytes) => Err(HttpRemote::refused("GET", path, status, &bytes)),
        }
    }
}

impl SyncRemote for HttpRemote {
    fn unencrypted(&self) -> bool {
        self.url.unencrypted
    }

    fn info(&mut self) -> Result<RemoteInfo, SyncError> {
        let info: ProtocolInfo = self.get_json("/v1/info")?;
        Ok(RemoteInfo {
            mailbox_id: info.mailbox_id,
            time_ms: info.time_ms,
            through: info.through,
        })
    }

    fn events_after(&mut self, after: i64, limit: usize) -> Result<RemotePage, SyncError> {
        let events: Vec<ProtocolEvent> =
            self.get_json(&format!("/v1/events?after={after}&limit={limit}"))?;
        Ok(RemotePage {
            through: events.last().map_or(0, |event| event.mailbox_number),
            events: events
                .into_iter()
                .map(|event| (event.mailbox_number, event.event))
                .collect(),
            skipped: Vec::new(),
        })
    }

    fn events_append(&mut self, events: &[EventWire]) -> Result<(), SyncError> {
        let body = serde_json::to_vec(events).map_err(|error| SyncError::Core(error.into()))?;
        let path = "/v1/events";
        match self.call(
            &self.agent_json,
            Method::POST,
            path,
            Some(("application/json", &body)),
        )? {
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
        match self.call(&self.agent_files, Method::GET, &path, None)? {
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
            &self.agent_files,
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
    fn a_password_in_a_refused_url_is_never_repeated() {
        for url in [
            "https://owner:test-secret-pw@sync.example.org",
            "ftp://owner:test-secret-pw@sync.example.org",
            "https://owner:test-secret-pw@sync.example.org/?x=1",
            "https://owner:test-secret-pw@",
            "owner:test-secret-pw@sync.example.org",
            "https://owner:test-secret-pw@exa mple.org",
        ] {
            let refused = server_url_check(url).unwrap_err();
            assert!(!refused.contains("test-secret-pw"), "{refused}");
        }
    }

    #[test]
    fn a_server_url_is_checked_and_plain_http_to_another_machine_is_marked() {
        for (url, base, unencrypted) in [
            (
                "https://sync.example.org",
                "https://sync.example.org",
                false,
            ),
            (
                "https://sync.example.org:8443/ezber/",
                "https://sync.example.org:8443/ezber",
                false,
            ),
            ("http://127.0.0.1:8470", "http://127.0.0.1:8470", false),
            ("http://127.1.2.3:8470", "http://127.1.2.3:8470", false),
            ("http://localhost:8470/", "http://localhost:8470", false),
            ("http://LOCALHOST:8470", "http://LOCALHOST:8470", false),
            ("http://[::1]:8470", "http://[::1]:8470", false),
            ("http://sync.example.org", "http://sync.example.org", true),
            ("http://192.168.1.10:8470", "http://192.168.1.10:8470", true),
            (
                "http://127.0.0.1.example.org",
                "http://127.0.0.1.example.org",
                true,
            ),
            (
                "http://localhost.example.org",
                "http://localhost.example.org",
                true,
            ),
            ("http://[::2]:8470", "http://[::2]:8470", true),
        ] {
            let checked = server_url_check(url).unwrap();
            assert_eq!(
                (checked.base.as_str(), checked.unencrypted),
                (base, unencrypted),
                "{url}"
            );
            assert_eq!(
                HttpRemote::new(url, "test-user", "test-password")
                    .unwrap()
                    .unencrypted(),
                unencrypted
            );
        }
        for url in [
            "http://localhost@example.org",
            "https://user:password@sync.example.org",
            "ftp://sync.example.org",
            "sync.example.org",
            "https://sync.example.org/?token=x",
            "https://sync.example.org/#x",
            "",
        ] {
            assert!(server_url_check(url).is_err(), "{url}");
            assert!(
                matches!(
                    HttpRemote::new(url, "test-user", "test-password"),
                    Err(SyncError::Config { .. })
                ),
                "{url}"
            );
        }
    }
}
