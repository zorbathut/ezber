//! Users: who may use the server, each with a password and data of their own, and the check of a request's credentials (HTTP Basic).
//!
//! A password is kept only as an argon2id hash (`password_hash`). Hashing is slow on purpose, so a request does not hash: once a user's credentials have been verified, a digest of them is kept in memory for the life of the process, with the stored hash they were verified against; a request whose credentials match the digest while the user's stored hash is still that one is let through without hashing. Every new hash has a new random salt, so a password changed, or a user removed and added again, takes effect at the next request. Guessing is bounded by hashing at most `SERVER_VERIFICATIONS_MAX` passwords at once, for everyone together, which also bounds the memory hashing takes; nothing refuses a right password unchecked, so no one who knows a user's name can keep that user's devices out. The password is the only secret, so it must be long (`USER_PASSWORD_LEN_MIN`). Many refused sign-ins are reported by name (`RefusedReport`), so that guessing shows.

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

/// Part of `server.db`'s persisted format.
pub(crate) const USER_SCHEMA: &str = "CREATE TABLE user (name TEXT PRIMARY KEY NOT NULL, password_phc TEXT NOT NULL, created_ms INTEGER NOT NULL) STRICT;";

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

/// The shortest password taken: the password is the only secret, and a guesser is held only to the server's pace (`SERVER_VERIFICATIONS_MAX`), so it must be too long to guess. **[guess]**
pub const USER_PASSWORD_LEN_MIN: usize = 12;

/// Refuses a password too short to keep guessers out, or one of more than one line (which no password file or prompt gives).
fn password_check(password: &str) -> Result<(), ServerError> {
    if password.contains(['\n', '\r']) {
        return Err(ServerError::User("a password is one line".to_string()));
    }
    if password.chars().count() < USER_PASSWORD_LEN_MIN {
        return Err(ServerError::User(format!(
            "a password must be at least {USER_PASSWORD_LEN_MIN} characters; anyone who knows the user name can try passwords, so use a long random one (`openssl rand -base64 18`, say)"
        )));
    }
    Ok(())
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
    password_check(password)?;
    let connection = server_open(paths)?;
    let added = connection.execute(
        "INSERT INTO user (name, password_phc, created_ms) VALUES (?1, ?2, ?3) ON CONFLICT (name) DO NOTHING",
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
    password_check(password)?;
    let connection = server_open(paths)?;
    let changed = connection.execute(
        "UPDATE user SET password_phc = ?2 WHERE name = ?1",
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

/// The most passwords hashed at once, for every request together; the others wait their turn, in order. Each hash takes 19 MiB, so hashing never takes more than about 40 MiB, and a flood of guesses gets through at 2 hashes' pace: about 160 guesses a second, measured on a desktop over loopback (debug build, dependencies optimised) (`measure_the_guesses_a_second_a_flood_gets`). **[measured]** A device already signed in waits on none of them.
pub const SERVER_VERIFICATIONS_MAX: usize = 2;

/// Refused sign-ins for one name within a minute from which they are reported.
pub const SERVER_REFUSED_REPORTED_FROM: u32 = 10;

/// The most names whose refusals are counted within a minute, and so the most reported; refusals for further names are counted together.
const REFUSED_NAMES_COUNTED_MAX: usize = 32;

/// What the server counts, for tests and for looking at.
#[derive(Debug, Default)]
pub struct ServerStats {
    /// Passwords verified against their slow hash.
    pub password_verifications: AtomicU64,
    /// The most verifications that ran at once.
    pub password_verifications_running_max: AtomicU64,
    /// Users looked up in `server.db` for a request.
    pub user_lookups: AtomicU64,
    password_verifications_running: AtomicU64,
}

struct Verified {
    digest: [u8; 32],
    /// The stored hash they were verified against.
    phc: String,
}

/// Refused sign-ins in the current minute, by name, so that guessing shows on the server's output: a line once a name passes `SERVER_REFUSED_REPORTED_FROM`, at most once a minute each, naming only the name.
struct RefusedReport {
    since: Instant,
    counts: HashMap<String, u32>,
    /// Refusals for names beyond `REFUSED_NAMES_COUNTED_MAX`, and for no valid name.
    others: u32,
}

impl RefusedReport {
    fn record(&mut self, name: Option<&str>) {
        if self.since.elapsed() >= Duration::from_secs(60) {
            self.since = Instant::now();
            self.counts.clear();
            self.others = 0;
        }
        let names = self.counts.len();
        let count = match name {
            Some(name) if names < REFUSED_NAMES_COUNTED_MAX || self.counts.contains_key(name) => {
                self.counts.entry(name.to_string()).or_insert(0)
            }
            _ => &mut self.others,
        };
        *count += 1;
        if *count == SERVER_REFUSED_REPORTED_FROM {
            match name {
                Some(name) if self.counts.contains_key(name) => eprintln!(
                    "ezber-server: {SERVER_REFUSED_REPORTED_FROM} refused sign-ins for user '{name}' in the last minute"
                ),
                _ => eprintln!(
                    "ezber-server: {SERVER_REFUSED_REPORTED_FROM} refused sign-ins for other names in the last minute"
                ),
            }
        }
    }
}

/// The credentials checked so far in this process.
pub(crate) struct Logins {
    verified: Mutex<HashMap<String, Verified>>,
    verifying: tokio::sync::Semaphore,
    refused: Mutex<RefusedReport>,
    /// A hash of no password, verified for a name that has none, so that an unknown name costs what a wrong password does.
    phc_none: String,
    stats: std::sync::Arc<ServerStats>,
}

impl Logins {
    pub(crate) fn new(stats: std::sync::Arc<ServerStats>) -> Logins {
        Logins {
            verified: Mutex::new(HashMap::new()),
            verifying: tokio::sync::Semaphore::new(SERVER_VERIFICATIONS_MAX),
            refused: Mutex::new(RefusedReport {
                since: Instant::now(),
                counts: HashMap::new(),
                others: 0,
            }),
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
        // Checked before the name is looked up or used in any path.
        if !protocol_user_name_valid(&name) {
            self.refused.lock().expect("never poisoned").record(None);
            return Ok(None);
        }
        self.stats.user_lookups.fetch_add(1, Ordering::SeqCst);
        let stored = {
            let paths = paths.clone();
            let name = name.clone();
            tokio::task::spawn_blocking(move || -> Result<Option<String>, ServerError> {
                Ok(server_db(&paths)?
                    .query_row(
                        "SELECT password_phc FROM user WHERE name = ?1",
                        [&name],
                        |row| row.get(0),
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
                .is_some_and(|known| known.digest == digest && known.phc == *stored)
            {
                return Ok(Some(name));
            }
        }
        let phc = stored.clone().unwrap_or_else(|| self.phc_none.clone());
        let matches = {
            let _turn = self
                .verifying
                .acquire()
                .await
                .expect("the semaphore is never closed");
            self.stats
                .password_verifications
                .fetch_add(1, Ordering::SeqCst);
            let running = self
                .stats
                .password_verifications_running
                .fetch_add(1, Ordering::SeqCst)
                + 1;
            self.stats
                .password_verifications_running_max
                .fetch_max(running, Ordering::SeqCst);
            let matches = tokio::task::spawn_blocking(move || password_verify(&phc, &password))
                .await
                .expect("verifying does not panic");
            self.stats
                .password_verifications_running
                .fetch_sub(1, Ordering::SeqCst);
            matches
        };
        match stored {
            Some(stored) if matches => {
                self.verified.lock().expect("never poisoned").insert(
                    name.clone(),
                    Verified {
                        digest,
                        phc: stored,
                    },
                );
                Ok(Some(name))
            }
            _ => {
                self.refused
                    .lock()
                    .expect("never poisoned")
                    .record(Some(&name));
                Ok(None)
            }
        }
    }
}

/// The name and password of an HTTP Basic `Authorization` header; the scheme's name in any case, as HTTP has it.
fn basic_parse(header: &str) -> Option<(String, String)> {
    let (scheme, encoded) = header.split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("basic") {
        return None;
    }
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(encoded.trim())
        .ok()?;
    let text = String::from_utf8(decoded).ok()?;
    let (name, password) = text.split_once(':')?;
    Some((name.to_string(), password.to_string()))
}
