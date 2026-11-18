//! Users: who may use the server, each with a password and data of their own, and the check of a request's credentials (HTTP Basic).
//!
//! A password is kept only as an argon2id hash (`password_hash`). Hashing is slow on purpose, so a request does not hash: once a user's credentials have been verified, a digest of them is kept in memory for the life of the process, with the user's credential version, which `server.db` raises at every password change; a request whose credentials match the digest at the current version is let through without hashing, and a change or a removal takes effect at the next request. Guessing is slowed by refusing, for a growing while, the credentials of a user with too many failed attempts (`LoginLimits`); credentials already verified keep working, so a device in use is not locked out by someone guessing.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::{Algorithm, Argon2, Params, Version};
use base64::Engine;
use ezber_sync::protocol::protocol_user_name_valid;
use rusqlite::{OptionalExtension, params};
use sha2::{Digest, Sha256};

use crate::{ServerError, ServerPaths, random_bytes, server_db, server_open, time_now_ms};

/// Part of `server.db`'s persisted format. `version` is raised at every password change.
pub(crate) const USER_SCHEMA: &str = "CREATE TABLE user (name TEXT PRIMARY KEY NOT NULL, password_phc TEXT NOT NULL, version INTEGER NOT NULL, created_ms INTEGER NOT NULL) STRICT;";

/// argon2id with OWASP's least recommended cost: 19 MiB of memory, 2 passes, 1 lane. About 20 ms on a desktop, run once per device per server start, not per request. The parameters are stored in each hash (PHC form), so raising them later leaves old hashes readable.
fn argon2() -> Argon2<'static> {
    Argon2::new(
        Algorithm::Argon2id,
        Version::V0x13,
        Params::new(19 * 1024, 2, 1, None).expect("the parameters are valid"),
    )
}

/// A password's hash in PHC form, with a random salt.
fn password_hash(password: &str) -> String {
    let salt = SaltString::encode_b64(&random_bytes()).expect("16 bytes make a salt");
    argon2()
        .hash_password(password.as_bytes(), &salt)
        .expect("hashing with valid parameters cannot fail")
        .to_string()
}

/// Whether `password` is the one `phc` was made from.
fn password_verify(phc: &str, password: &str) -> bool {
    match PasswordHash::new(phc) {
        Ok(hash) => argon2().verify_password(password.as_bytes(), &hash).is_ok(),
        // `server.db` holds only hashes this program made.
        Err(error) => panic!("a stored password hash does not parse: {error}"),
    }
}

fn name_check(name: &str) -> Result<(), ServerError> {
    if protocol_user_name_valid(name) {
        return Ok(());
    }
    Err(ServerError::User(format!(
        "{name:?} is not a user name: 1 to 32 lowercase letters, digits, - and _"
    )))
}

/// Adds a user with `password`.
pub fn user_add(paths: &ServerPaths, name: &str, password: &str) -> Result<(), ServerError> {
    name_check(name)?;
    let connection = server_open(paths)?;
    let added = connection.execute(
        "INSERT INTO user (name, password_phc, version, created_ms) VALUES (?1, ?2, 1, ?3) ON CONFLICT (name) DO NOTHING",
        params![name, password_hash(password), time_now_ms()],
    )?;
    if added == 0 {
        return Err(ServerError::User(format!(
            "there is a user {name:?} already"
        )));
    }
    Ok(())
}

/// Gives a user a new password; the old one is refused from the next request on, on every device.
pub fn user_password(paths: &ServerPaths, name: &str, password: &str) -> Result<(), ServerError> {
    name_check(name)?;
    let connection = server_open(paths)?;
    let changed = connection.execute(
        "UPDATE user SET password_phc = ?2, version = version + 1 WHERE name = ?1",
        params![name, password_hash(password)],
    )?;
    if changed == 0 {
        return Err(ServerError::User(format!("there is no user {name:?}")));
    }
    Ok(())
}

/// Removes a user: their credentials are refused from the next request on. Their data stays in `users/<name>/`, and comes back with the name if it is added again.
pub fn user_remove(paths: &ServerPaths, name: &str) -> Result<(), ServerError> {
    name_check(name)?;
    let connection = server_open(paths)?;
    if connection.execute("DELETE FROM user WHERE name = ?1", [name])? == 0 {
        return Err(ServerError::User(format!("there is no user {name:?}")));
    }
    Ok(())
}

/// The users' names, sorted.
pub fn user_names(paths: &ServerPaths) -> Result<Vec<String>, ServerError> {
    let connection = server_open(paths)?;
    let mut statement = connection.prepare("SELECT name FROM user ORDER BY name")?;
    let names = statement
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<Vec<String>>>()?;
    Ok(names)
}

/// How failed logins are slowed.
#[derive(Clone, Copy, Debug)]
pub struct LoginLimits {
    /// Failed attempts allowed before the user's credentials are refused for a while: room for a few typing mistakes.
    pub failures_free: u32,
    /// How long they are refused after the first failure beyond those; each further failure doubles it.
    pub lock_first: Duration,
    /// The longest they are refused at once: an online guesser gets a few hundred tries a day at most, while the owner who mistyped waits minutes, not days.
    pub lock_max: Duration,
}

impl LoginLimits {
    pub const DEFAULT: LoginLimits = LoginLimits {
        failures_free: 5,
        lock_first: Duration::from_secs(2),
        lock_max: Duration::from_secs(10 * 60),
    };
}

/// What the server counts, for tests and for looking at.
#[derive(Debug, Default)]
pub struct ServerStats {
    /// Passwords verified against their slow hash.
    pub password_verifications: AtomicU64,
}

struct Verified {
    digest: [u8; 32],
    version: i64,
}

struct Failures {
    count: u32,
    until: Option<Instant>,
}

/// How many names' failures are remembered before those no longer refused are forgotten, so that guessing many names cannot fill memory.
const LOGIN_FAILURES_KEPT_MAX: usize = 4096;

/// The credentials checked so far in this process.
pub(crate) struct Logins {
    limits: LoginLimits,
    verified: Mutex<HashMap<String, Verified>>,
    failures: Mutex<HashMap<String, Failures>>,
    /// A hash of no password, verified for a name that has none, so that an unknown name costs what a wrong password does.
    phc_none: String,
    stats: std::sync::Arc<ServerStats>,
}

/// A user's stored credentials.
struct Stored {
    phc: String,
    version: i64,
}

impl Logins {
    pub(crate) fn new(limits: LoginLimits, stats: std::sync::Arc<ServerStats>) -> Logins {
        Logins {
            limits,
            verified: Mutex::new(HashMap::new()),
            failures: Mutex::new(HashMap::new()),
            phc_none: password_hash(&hex::encode(random_bytes())),
            stats,
        }
    }

    fn digest(name: &str, password: &str) -> [u8; 32] {
        let mut hasher = Sha256::new();
        hasher.update(name.as_bytes());
        hasher.update([0]);
        hasher.update(password.as_bytes());
        hasher.finalize().into()
    }

    /// The user an `Authorization` header's credentials are those of; None for any failure, told apart for no one.
    pub(crate) async fn check(
        &self,
        paths: &ServerPaths,
        header: Option<&str>,
    ) -> Result<Option<String>, ServerError> {
        let Some((name, password)) = header.and_then(basic_parse) else {
            return Ok(None);
        };
        if !protocol_user_name_valid(&name) {
            return Ok(None);
        }
        let stored = {
            let paths = paths.clone();
            let name = name.clone();
            tokio::task::spawn_blocking(move || -> Result<Option<Stored>, ServerError> {
                Ok(server_db(&paths)?
                    .query_row(
                        "SELECT password_phc, version FROM user WHERE name = ?1",
                        [&name],
                        |row| {
                            Ok(Stored {
                                phc: row.get(0)?,
                                version: row.get(1)?,
                            })
                        },
                    )
                    .optional()?)
            })
            .await
            .expect("the lookup does not panic")?
        };
        let digest = Logins::digest(&name, &password);
        if let Some(stored) = &stored {
            let verified = self.verified.lock().expect("never poisoned");
            if verified
                .get(&name)
                .is_some_and(|known| known.digest == digest && known.version == stored.version)
            {
                return Ok(Some(name));
            }
        }
        if self.refused_now(&name) {
            return Ok(None);
        }
        let phc = stored
            .as_ref()
            .map_or_else(|| self.phc_none.clone(), |stored| stored.phc.clone());
        self.stats
            .password_verifications
            .fetch_add(1, Ordering::SeqCst);
        let matches = tokio::task::spawn_blocking(move || password_verify(&phc, &password))
            .await
            .expect("verifying does not panic");
        match stored {
            Some(stored) if matches => {
                self.verified.lock().expect("never poisoned").insert(
                    name.clone(),
                    Verified {
                        digest,
                        version: stored.version,
                    },
                );
                self.failures.lock().expect("never poisoned").remove(&name);
                Ok(Some(name))
            }
            _ => {
                self.failure_record(&name);
                Ok(None)
            }
        }
    }

    /// Whether the name's credentials are refused for now, after too many failures.
    fn refused_now(&self, name: &str) -> bool {
        let failures = self.failures.lock().expect("never poisoned");
        failures
            .get(name)
            .and_then(|failures| failures.until)
            .is_some_and(|until| Instant::now() < until)
    }

    fn failure_record(&self, name: &str) {
        let mut failures = self.failures.lock().expect("never poisoned");
        if failures.len() >= LOGIN_FAILURES_KEPT_MAX {
            let now = Instant::now();
            failures.retain(|_, failures| failures.until.is_some_and(|until| now < until));
        }
        let entry = failures.entry(name.to_string()).or_insert(Failures {
            count: 0,
            until: None,
        });
        entry.count += 1;
        if let Some(beyond) = entry.count.checked_sub(self.limits.failures_free + 1) {
            let lock = self
                .limits
                .lock_first
                .saturating_mul(2u32.saturating_pow(beyond.min(30)))
                .min(self.limits.lock_max);
            entry.until = Some(Instant::now() + lock);
        }
    }
}

/// The name and password of an HTTP Basic `Authorization` header.
fn basic_parse(header: &str) -> Option<(String, String)> {
    let encoded = header.strip_prefix("Basic ")?;
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(encoded.trim())
        .ok()?;
    let text = String::from_utf8(decoded).ok()?;
    let (name, password) = text.split_once(':')?;
    Some((name.to_string(), password.to_string()))
}
