//! The server over HTTPS (`SyncTransport` for `shuhari-server`, `protocol`): blocking, with its own TLS and certificate roots (rustls and the Mozilla roots built in), so that it asks nothing of the platform and runs alike on a desktop and on Android. Plain HTTP is taken too, and a round over it to another machine warns (`SyncWarning::Unencrypted`).

use std::collections::BTreeSet;
use std::time::Duration;

use base64::Engine;
use serde::Serialize;
use serde::de::DeserializeOwned;
use shuhari_core::store_file::FILE_SNAPSHOT_SIZE_MAX;
use ureq::Agent;
use ureq::http::{Method, Request, Uri};
use zeroize::Zeroizing;

use crate::crypt::{AccountSalt, CRYPT_ACCOUNT_SALT_LEN};
use crate::protocol::{
    PROTOCOL_MAILBOX_CHANGED, ProtocolAccount, ProtocolAccountSetup, ProtocolAppended,
    ProtocolError, ProtocolInfo, ProtocolLink, ProtocolPasswordChange, ProtocolRecord,
    ProtocolRecordNew, ProtocolSalt,
};
use crate::remote::SyncError;
use crate::transport::{LinkSealed, RecordSealed, SyncTransport, TransportInfo};

/// How long one call that sends or receives JSON (all but a file) may take in all, from connecting to the last byte of its answer: the largest page of events at a slow connection's pace, so that a server or a network that goes silent fails the round rather than holding it. **[guess]**
pub const HTTP_CALL_TIMEOUT: Duration = Duration::from_secs(120);
/// How long a connection may take to open.
const HTTP_CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
/// How long the server may take to start answering: it checks a snapshot it is sent before it answers.
const HTTP_RESPONSE_TIMEOUT: Duration = Duration::from_secs(120);
/// How long sending or receiving one file may take: the largest file at a slow phone connection's pace. **[guess]** The HTTP library has no limit on a pause within a body, so a transfer that stalls holds its round until this runs out.
const HTTP_BODY_TIMEOUT: Duration = Duration::from_secs(30 * 60);
/// The most a blob's answer may hold: the largest file, with room to spare.
const HTTP_FILE_RESPONSE_MAX: u64 = 2 * FILE_SNAPSHOT_SIZE_MAX;

/// The most any other answer (JSON) may hold, far below a file's: the largest honest ones are a page of records (`PROTOCOL_EVENTS_PAGE_BYTES` and one record more, in base64: tens of MiB at most) and a user's links (`shuhari-server`'s `links_max`, 100,000 of about 500 bytes each as JSON: about 50 MiB), so that a server sending without end is cut off before the device runs out of memory.
pub const HTTP_JSON_RESPONSE_MAX: u64 = 64 << 20;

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

/// A server reached over HTTP(S), below encryption (`SyncTransport`), and the account's own requests (`account`).
pub struct HttpTransport {
    /// For the calls that move JSON, each held to `HTTP_CALL_TIMEOUT` in all and its answer to `HTTP_JSON_RESPONSE_MAX`.
    agent_json: Agent,
    /// For blobs, each body held to `HTTP_BODY_TIMEOUT` and its answer to `HTTP_FILE_RESPONSE_MAX`.
    agent_files: Agent,
    url: ServerUrl,
    /// None for the one request made before signing in (`salt_get`).
    authorization: Option<Zeroizing<String>>,
}

fn base64_decode(path: &str, text: &str) -> Result<Vec<u8>, SyncError> {
    base64::engine::general_purpose::STANDARD
        .decode(text)
        .map_err(|error| SyncError::Remote {
            detail: format!("{path}: an answer no server sends: {error}"),
        })
}

fn base64_encode(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

impl HttpTransport {
    /// A client for the server at `server_url` (refused unless `server_url_check` takes it), sending the user's name and `secret` (HTTP Basic) with every request: `auth` as text (`crypt::PasswordKeys::auth_text`), or a setup code.
    pub fn new(server_url: &str, user: &str, secret: &str) -> Result<HttpTransport, SyncError> {
        HttpTransport::with_call_timeout(server_url, user, secret, HTTP_CALL_TIMEOUT)
    }

    /// `new` with each JSON call held to `call` in all: a test seam, so that a test sees a silent server fail in seconds.
    #[doc(hidden)]
    pub fn with_call_timeout(
        server_url: &str,
        user: &str,
        secret: &str,
        call: Duration,
    ) -> Result<HttpTransport, SyncError> {
        let url = server_url_check(server_url).map_err(|detail| SyncError::Config { detail })?;
        let config = || {
            Agent::config_builder()
                .http_status_as_error(false)
                // A redirect would carry the credentials elsewhere.
                .max_redirects(0)
                // No proxy from the environment: the server is reached directly, as on a phone.
                .proxy(None)
                .timeout_connect(Some(HTTP_CONNECT_TIMEOUT))
                .timeout_recv_response(Some(HTTP_RESPONSE_TIMEOUT))
        };
        let credentials = Zeroizing::new(format!("{user}:{secret}"));
        Ok(HttpTransport {
            agent_json: config().timeout_global(Some(call)).build().into(),
            agent_files: config()
                .timeout_send_body(Some(HTTP_BODY_TIMEOUT))
                .timeout_recv_body(Some(HTTP_BODY_TIMEOUT))
                .build()
                .into(),
            url,
            authorization: Some(Zeroizing::new(format!(
                "Basic {}",
                base64_encode(credentials.as_bytes())
            ))),
        })
    }

    /// A client for the one request made without credentials, `salt_get`.
    pub fn anonymous(server_url: &str) -> Result<HttpTransport, SyncError> {
        let mut transport = HttpTransport::new(server_url, "", "")?;
        transport.authorization = None;
        Ok(transport)
    }

    /// The account salt of `user` (`GET /v1/salt`): the account's, or the server's stand-in for a name with no account set up, which then signs nothing in.
    pub fn salt_get(&self, user: &str) -> Result<AccountSalt, SyncError> {
        let path = format!("/v1/salt?user={user}");
        let salt: ProtocolSalt = self.get_json(&path)?;
        hex::decode(&salt.account_salt)
            .ok()
            .and_then(|bytes| AccountSalt::try_from(bytes).ok())
            .ok_or_else(|| SyncError::Remote {
                detail: format!("{path}: an answer no server sends: the salt is not {CRYPT_ACCOUNT_SALT_LEN} bytes in hexadecimal"),
            })
    }

    /// Sends a request; its status and body, or what went wrong on the way. A 401 is `SyncError::CredentialsRefused`, whatever the request.
    fn call(
        &self,
        agent: &Agent,
        method: Method,
        path: &str,
        body: Option<(&str, &[u8])>,
    ) -> Result<(u16, Vec<u8>), SyncError> {
        let limit = if std::ptr::eq(agent, &self.agent_files) {
            HTTP_FILE_RESPONSE_MAX
        } else {
            HTTP_JSON_RESPONSE_MAX
        };
        let request = Request::builder()
            .method(method.clone())
            .uri(format!("{}{path}", self.url.base));
        let request = match &self.authorization {
            Some(authorization) => request.header("Authorization", authorization.as_str()),
            None => request,
        };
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
            .limit(limit)
            .read_to_vec()
            .map_err(|error| failed(&error))?;
        if status == 401 {
            return Err(SyncError::CredentialsRefused);
        }
        Ok((status, bytes))
    }

    /// A failure the server reported, with what it said, naming the event it was about.
    fn refused(method: &str, path: &str, status: u16, bytes: &[u8]) -> SyncError {
        let detail = match serde_json::from_slice::<ProtocolError>(bytes) {
            Ok(ProtocolError {
                error,
                event_id: Some(event_id),
            }) => format!("{method} {path}: HTTP {status}: event {event_id}: {error}"),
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

    /// Whether a 409's body is the refusal of a write meant for a mailbox no longer the account's.
    fn mailbox_changed(bytes: &[u8]) -> bool {
        serde_json::from_slice::<ProtocolError>(bytes)
            .is_ok_and(|error| error.error == PROTOCOL_MAILBOX_CHANGED)
    }

    fn json<T: DeserializeOwned>(path: &str, bytes: &[u8]) -> Result<T, SyncError> {
        serde_json::from_slice(bytes).map_err(|error| SyncError::Remote {
            detail: format!("{path}: an answer no server sends: {error}"),
        })
    }

    fn get_json<T: DeserializeOwned>(&self, path: &str) -> Result<T, SyncError> {
        match self.call(&self.agent_json, Method::GET, path, None)? {
            (200, bytes) => HttpTransport::json(path, &bytes),
            (status, bytes) => Err(HttpTransport::refused("GET", path, status, &bytes)),
        }
    }

    /// Sends `body` as JSON; the answer's status and body.
    fn send_json(
        &self,
        method: Method,
        path: &str,
        body: &impl Serialize,
    ) -> Result<(u16, Vec<u8>), SyncError> {
        let body = serde_json::to_vec(body).map_err(|error| SyncError::Core(error.into()))?;
        self.call(
            &self.agent_json,
            method,
            path,
            Some(("application/json", &body)),
        )
    }

    /// Sets the account up (`PUT /v1/account`, under the setup code): whether it was set up by this request; false when another request set it up first (409) or the code is not taken (401: wrong, or used already).
    pub fn account_setup(&self, setup: &ProtocolAccountSetup) -> Result<bool, SyncError> {
        let path = "/v1/account";
        match self.send_json(Method::PUT, path, setup) {
            Ok((204, _)) => Ok(true),
            Ok((409, _)) | Err(SyncError::CredentialsRefused) => Ok(false),
            Ok((status, bytes)) => Err(HttpTransport::refused("PUT", path, status, &bytes)),
            Err(error) => Err(error),
        }
    }

    /// The account's wrapped key and key check (`GET /v1/account`); `SyncError::CredentialsRefused` for a wrong password.
    pub fn account_get(&self) -> Result<ProtocolAccount, SyncError> {
        self.get_json("/v1/account")
    }

    /// Gives the account a new password (`POST /v1/password`).
    pub fn password_change(&self, change: &ProtocolPasswordChange) -> Result<(), SyncError> {
        let path = "/v1/password";
        match self.send_json(Method::POST, path, change)? {
            (204, _) => Ok(()),
            (status, bytes) => Err(HttpTransport::refused("POST", path, status, &bytes)),
        }
    }
}

impl SyncTransport for HttpTransport {
    fn unencrypted(&self) -> bool {
        self.url.unencrypted
    }

    fn info(&mut self) -> Result<TransportInfo, SyncError> {
        let path = "/v1/info";
        let info: ProtocolInfo = self.get_json(path)?;
        Ok(TransportInfo {
            mailbox_id: info.mailbox_id,
            time_ms: info.time_ms,
            through: info.through,
            key_check: hex::decode(&info.key_check).map_err(|error| SyncError::Remote {
                detail: format!("{path}: an answer no server sends: {error}"),
            })?,
        })
    }

    fn records_after(
        &mut self,
        after: i64,
        limit: usize,
    ) -> Result<Vec<(i64, RecordSealed)>, SyncError> {
        let path = format!("/v1/events?after={after}&limit={limit}");
        let records: Vec<ProtocolRecord> = self.get_json(&path)?;
        records
            .into_iter()
            .map(|record| {
                Ok((
                    record.number,
                    RecordSealed {
                        sealed: base64_decode(&path, &record.record)?,
                        event_id: record.event_id,
                    },
                ))
            })
            .collect()
    }

    fn records_append(
        &mut self,
        mailbox_id: &str,
        records: &[RecordSealed],
    ) -> Result<(), SyncError> {
        let path = &format!("/v1/events?mailbox_id={mailbox_id}");
        let body: Vec<ProtocolRecordNew> = records
            .iter()
            .map(|record| ProtocolRecordNew {
                event_id: record.event_id.clone(),
                record: base64_encode(&record.sealed),
            })
            .collect();
        match self.send_json(Method::POST, path, &body)? {
            (200, bytes) => HttpTransport::json::<ProtocolAppended>(path, &bytes).map(|_| ()),
            (409, bytes) if HttpTransport::mailbox_changed(&bytes) => {
                Err(SyncError::MailboxChanged)
            }
            (status, bytes) => Err(HttpTransport::refused("POST", path, status, &bytes)),
        }
    }

    fn blobs_held(&mut self, ids: &[String]) -> Result<BTreeSet<String>, SyncError> {
        let path = "/v1/blobs/held";
        match self.send_json(Method::POST, path, &ids)? {
            (200, bytes) => Ok(HttpTransport::json::<Vec<String>>(path, &bytes)?
                .into_iter()
                .collect()),
            (status, bytes) => Err(HttpTransport::refused("POST", path, status, &bytes)),
        }
    }

    fn blob_get(&mut self, id: &str) -> Result<Option<Vec<u8>>, SyncError> {
        let path = format!("/v1/blobs/{id}");
        match self.call(&self.agent_files, Method::GET, &path, None)? {
            (200, bytes) => Ok(Some(bytes)),
            (404, _) => Ok(None),
            (status, bytes) => Err(HttpTransport::refused("GET", &path, status, &bytes)),
        }
    }

    fn blob_put(&mut self, id: &str, sealed: &[u8]) -> Result<(), SyncError> {
        let path = format!("/v1/blobs/{id}");
        match self.call(
            &self.agent_files,
            Method::PUT,
            &path,
            Some(("application/octet-stream", sealed)),
        )? {
            (201 | 204, _) => Ok(()),
            (status, bytes) => Err(HttpTransport::refused("PUT", &path, status, &bytes)),
        }
    }

    fn links(&mut self) -> Result<Vec<LinkSealed>, SyncError> {
        let path = "/v1/links";
        let links: Vec<ProtocolLink> = self.get_json(path)?;
        links
            .into_iter()
            .map(|link| {
                Ok(LinkSealed {
                    sealed: base64_decode(path, &link.record)?,
                    id: link.id,
                })
            })
            .collect()
    }

    fn link_put(&mut self, mailbox_id: &str, link: &LinkSealed) -> Result<(), SyncError> {
        let path = format!("/v1/links/{}?mailbox_id={mailbox_id}", link.id);
        match self.call(
            &self.agent_json,
            Method::PUT,
            &path,
            Some(("application/octet-stream", &link.sealed)),
        )? {
            (201 | 204, _) => Ok(()),
            (409, bytes) if HttpTransport::mailbox_changed(&bytes) => {
                Err(SyncError::MailboxChanged)
            }
            (status, bytes) => Err(HttpTransport::refused("PUT", &path, status, &bytes)),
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
                "https://sync.example.org:8443/shuhari/",
                "https://sync.example.org:8443/shuhari",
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
                HttpTransport::new(url, "test-user", "test-secret")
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
                    HttpTransport::new(url, "test-user", "test-secret"),
                    Err(SyncError::Config { .. })
                ),
                "{url}"
            );
        }
    }
}
