//! Users: who may use the server, and the check of a request's credentials (HTTP Basic). The operator adds a user and gives its owner the setup code printed (`user_add`); the owner's first device sets the account up with it (`PUT /v1/account`), choosing the password there, and from then on every device signs in with `auth`, a secret it derives from the password and never the password itself. The server keeps only each secret's hash (`protocol_secret_hash`): the setup code's until the account is set up, then `auth`'s.
//!
//! Each user's row carries a `generation`, drawn anew when the user is added or reset, and their data lives under `users/<name>/<generation>/`: a reset gives the account a directory no request checked against the old row can reach.

use std::collections::BTreeMap;

use base64::Engine;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use shuhari_sync::protocol::{protocol_secret_hash, protocol_user_name_valid};

use crate::{ServerError, ServerPaths, dir_remove, random_bytes, server_open, time_now_ms};

/// Part of `server.db`'s persisted format. `state` is `new` until the account's first device sets it up with the setup code, whose hash `setup_hash` holds; `ready` once it has, with `auth_hash` (the hash of the secret its devices sign in with), `wrapped_mk` (the account's key, wrapped on the device under the password's key) and `key_check` (by which a device tells its key is the account's) and `account_salt` (which the password was stretched with, given to any device about to sign in, `shuhari_sync::crypt::AccountSalt`). `generation` names the directory of the account's data.
pub(crate) const USER_SCHEMA: &str = "
CREATE TABLE user (
    name TEXT PRIMARY KEY NOT NULL CHECK (length(name) BETWEEN 1 AND 32 AND name NOT GLOB '*[^a-z0-9_-]*'),
    state TEXT NOT NULL CHECK (state IN ('new', 'ready')),
    generation TEXT NOT NULL CHECK (length(generation) = 32 AND generation NOT GLOB '*[^0-9a-f]*'),
    setup_hash TEXT CHECK (length(setup_hash) = 64 AND setup_hash NOT GLOB '*[^0-9a-f]*'),
    auth_hash TEXT CHECK (length(auth_hash) = 64 AND auth_hash NOT GLOB '*[^0-9a-f]*'),
    wrapped_mk BLOB CHECK (length(wrapped_mk) > 0),
    key_check BLOB CHECK (length(key_check) = 16),
    account_salt BLOB CHECK (length(account_salt) = 16),
    created_ms INTEGER NOT NULL,
    CHECK (
        (state = 'new' AND setup_hash IS NOT NULL AND auth_hash IS NULL AND wrapped_mk IS NULL AND key_check IS NULL AND account_salt IS NULL)
        OR (state = 'ready' AND setup_hash IS NULL AND auth_hash IS NOT NULL AND wrapped_mk IS NOT NULL AND key_check IS NOT NULL AND account_salt IS NOT NULL)
    )
) STRICT;
";

/// Where a user's account stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UserState {
    /// Waiting for its first device to set it up with the setup code.
    New,
    /// Set up: its devices sign in with the password.
    Ready,
}

impl UserState {
    /// The state as `server.db` holds it, which its CHECK keeps to the two.
    fn parse(word: &str) -> rusqlite::Result<UserState> {
        match word {
            "new" => Ok(UserState::New),
            "ready" => Ok(UserState::Ready),
            other => Err(rusqlite::Error::FromSqlConversionFailure(
                0,
                rusqlite::types::Type::Text,
                format!("{other:?} is no user state").into(),
            )),
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            UserState::New => "new",
            UserState::Ready => "ready",
        }
    }
}

/// A user as `user_list` gives them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserListed {
    pub name: String,
    pub state: UserState,
}

/// A user's row, as a request's credentials are checked against it.
pub(crate) enum UserRow {
    New {
        generation: String,
        setup_hash: String,
    },
    Ready {
        generation: String,
        auth_hash: String,
        wrapped_mk: Vec<u8>,
        key_check: Vec<u8>,
    },
}

/// The row of the user `name`, if there is one.
pub(crate) fn user_lookup(
    connection: &Connection,
    name: &str,
) -> rusqlite::Result<Option<UserRow>> {
    connection
        .query_row(
            "SELECT state, generation, setup_hash, auth_hash, wrapped_mk, key_check FROM user WHERE name = ?1",
            [name],
            |row| {
                Ok(match UserState::parse(&row.get::<_, String>(0)?)? {
                    UserState::New => UserRow::New {
                        generation: row.get(1)?,
                        setup_hash: row.get(2)?,
                    },
                    UserState::Ready => UserRow::Ready {
                        generation: row.get(1)?,
                        auth_hash: row.get(3)?,
                        wrapped_mk: row.get(4)?,
                        key_check: row.get(5)?,
                    },
                })
            },
        )
        .optional()
}

/// The account salt of the user `name`, if their account is set up.
pub(crate) fn account_salt_lookup(
    connection: &Connection,
    name: &str,
) -> rusqlite::Result<Option<Vec<u8>>> {
    Ok(connection
        .query_row(
            "SELECT account_salt FROM user WHERE name = ?1 AND state = 'ready'",
            [name],
            |row| row.get(0),
        )
        .optional()?
        .flatten())
}

/// Every user's generation, by name.
pub(crate) fn user_generations(
    connection: &Connection,
) -> rusqlite::Result<BTreeMap<String, String>> {
    let mut statement = connection.prepare("SELECT name, generation FROM user")?;
    statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect()
}

/// Sets up the account `name` of `generation`, waiting for its first device; whether it did (false when it was set up already, or reset since).
pub(crate) fn account_ready_set(
    connection: &Connection,
    name: &str,
    generation: &str,
    auth_hash: &str,
    wrapped_mk: &[u8],
    key_check: &[u8],
    account_salt: &[u8],
) -> rusqlite::Result<bool> {
    Ok(connection.execute(
        "UPDATE user SET state = 'ready', setup_hash = NULL, auth_hash = ?3, wrapped_mk = ?4, key_check = ?5, account_salt = ?6 WHERE name = ?1 AND state = 'new' AND generation = ?2",
        params![name, generation, auth_hash, wrapped_mk, key_check, account_salt],
    )? == 1)
}

/// Gives the account `name` of `generation` a new `auth` hash and wrapped key, if `auth_hash` is still its own; whether it did (false when the password was changed, or the account reset or removed, since).
pub(crate) fn account_auth_set(
    connection: &Connection,
    name: &str,
    generation: &str,
    auth_hash: &str,
    auth_hash_new: &str,
    wrapped_mk: &[u8],
    account_salt: &[u8],
) -> rusqlite::Result<bool> {
    Ok(connection.execute(
        "UPDATE user SET auth_hash = ?4, wrapped_mk = ?5, account_salt = ?6 WHERE name = ?1 AND generation = ?2 AND state = 'ready' AND auth_hash = ?3",
        params![name, generation, auth_hash, auth_hash_new, wrapped_mk, account_salt],
    )? == 1)
}

fn name_check(name: &str) -> Result<(), ServerError> {
    if protocol_user_name_valid(name) {
        return Ok(());
    }
    Err(ServerError::User(format!(
        "{name:?} is not a user name: 1 to 32 lowercase letters, digits, - and _"
    )))
}

/// The alphabet of a setup code: lowercase letters and the digits that are not easily taken for them (RFC 4648's base32, in lowercase).
const SETUP_CODE_ALPHABET: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";

/// A new setup code: 128 random bits as 26 characters of `SETUP_CODE_ALPHABET`, in dash-separated groups of four to be read out and typed. Random and long, so a fast hash of it is safe to keep (`protocol_secret_hash`).
fn setup_code_new() -> String {
    let mut chars = Vec::with_capacity(26);
    let (mut buffer, mut bits) = (0u32, 0u32);
    for byte in random_bytes() {
        buffer = (buffer << 8) | u32::from(byte);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            chars.push(SETUP_CODE_ALPHABET[((buffer >> bits) & 31) as usize]);
        }
        buffer &= (1 << bits) - 1;
    }
    // The last 3 bits, padded with zeros to a character.
    chars.push(SETUP_CODE_ALPHABET[((buffer << (5 - bits)) & 31) as usize]);
    chars
        .chunks(4)
        .map(|group| std::str::from_utf8(group).expect("the alphabet is ASCII"))
        .collect::<Vec<_>>()
        .join("-")
}

/// The hash of a setup code as `server.db` keeps it: of the code as a device sends it (`protocol_setup_code_canonical`), which the code as printed is already but for its dashes.
fn setup_hash(code: &str) -> String {
    protocol_secret_hash(&shuhari_sync::protocol::protocol_setup_code_canonical(code))
}

fn generation_new() -> String {
    hex::encode(random_bytes())
}

/// Adds a user, waiting for its first device; the setup code that device sets the account up with.
pub fn user_add(paths: &ServerPaths, name: &str) -> Result<String, ServerError> {
    name_check(name)?;
    let code = setup_code_new();
    let connection = server_open(paths)?;
    let added = connection.execute(
        "INSERT INTO user (name, state, generation, setup_hash, created_ms) VALUES (?1, 'new', ?2, ?3, ?4) ON CONFLICT (name) DO NOTHING",
        params![name, generation_new(), setup_hash(&code), time_now_ms()],
    )?;
    if added == 0 {
        return Err(ServerError::User(format!(
            "there is a user {name:?} already"
        )));
    }
    Ok(code)
}

/// Sets a user back to waiting for a first device, under a new setup code and a new generation, and deletes their data: every device's credentials are refused from the next request on, and the device that sets the account up again makes it a new key. The new setup code.
pub fn user_reset(paths: &ServerPaths, name: &str) -> Result<String, ServerError> {
    name_check(name)?;
    let code = setup_code_new();
    let mut connection = server_open(paths)?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let Some(old) = transaction
        .query_row(
            "SELECT generation FROM user WHERE name = ?1",
            [name],
            |row| row.get::<_, String>(0),
        )
        .optional()?
    else {
        return Err(ServerError::User(format!("there is no user {name:?}")));
    };
    transaction.execute(
        "UPDATE user SET state = 'new', generation = ?2, setup_hash = ?3, auth_hash = NULL, wrapped_mk = NULL, key_check = NULL, account_salt = NULL WHERE name = ?1",
        params![name, generation_new(), setup_hash(&code)],
    )?;
    transaction.commit()?;
    // The row first, so that no request is let into the old data once it starts going.
    data_remove(paths, name, &old);
    Ok(code)
}

/// Deletes a user's data of `generation`, and their directory if that leaves it empty. A failure is told, not returned: the row has changed already, and what is left is no row's, removed at the server's next start.
fn data_remove(paths: &ServerPaths, name: &str, generation: &str) {
    if let Err(error) = dir_remove(&paths.generation_dir(name, generation)) {
        eprintln!(
            "shuhari-server: warning: the old data could not be deleted now ({error}); the server deletes it when it next starts"
        );
        return;
    }
    match std::fs::remove_dir(paths.user_dir(name)) {
        Ok(()) => {}
        // Never set up, so never made; or holding a newer generation, made by the user added again meanwhile.
        Err(error)
            if matches!(
                error.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::DirectoryNotEmpty
            ) => {}
        Err(error) => eprintln!(
            "shuhari-server: warning: {} could not be deleted now ({error}); the server deletes it when it next starts",
            paths.user_dir(name).display()
        ),
    }
}

/// Removes a user and deletes their data; their credentials are refused from the next request on.
pub fn user_remove(paths: &ServerPaths, name: &str) -> Result<(), ServerError> {
    name_check(name)?;
    let mut connection = server_open(paths)?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let Some(generation) = transaction
        .query_row(
            "SELECT generation FROM user WHERE name = ?1",
            [name],
            |row| row.get::<_, String>(0),
        )
        .optional()?
    else {
        return Err(ServerError::User(format!("there is no user {name:?}")));
    };
    transaction.execute("DELETE FROM user WHERE name = ?1", [name])?;
    transaction.commit()?;
    // Only this generation's: the name may have been added again meanwhile, by another process, and its new data must stay.
    data_remove(paths, name, &generation);
    Ok(())
}

/// The users, sorted by name.
pub fn user_list(paths: &ServerPaths) -> Result<Vec<UserListed>, ServerError> {
    let connection = server_open(paths)?;
    let mut statement = connection.prepare("SELECT name, state FROM user ORDER BY name")?;
    let users = statement
        .query_map([], |row| {
            Ok(UserListed {
                name: row.get(0)?,
                state: UserState::parse(&row.get::<_, String>(1)?)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<UserListed>>>()?;
    Ok(users)
}

/// The name and secret of an HTTP Basic `Authorization` header; the scheme's name in any case, as HTTP has it.
pub(crate) fn basic_parse(header: &str) -> Option<(String, String)> {
    let (scheme, encoded) = header.split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("basic") {
        return None;
    }
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(encoded.trim())
        .ok()?;
    let text = String::from_utf8(decoded).ok()?;
    let (name, secret) = text.split_once(':')?;
    Some((name.to_string(), secret.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_setup_code_is_26_base32_characters_in_groups_of_four_and_random() {
        let code = setup_code_new();
        let groups: Vec<&str> = code.split('-').collect();
        assert_eq!(
            groups.iter().map(|group| group.len()).collect::<Vec<_>>(),
            [4, 4, 4, 4, 4, 4, 2],
            "{code}"
        );
        let canonical = shuhari_sync::protocol::protocol_setup_code_canonical(&code);
        assert_eq!(canonical, code.replace('-', ""));
        assert!(
            canonical.bytes().all(|b| SETUP_CODE_ALPHABET.contains(&b)),
            "{code}"
        );
        // The last character carries 3 bits and two zeros: one of the 8 characters whose low two bits are zero.
        let last = SETUP_CODE_ALPHABET
            .iter()
            .position(|&b| b == *canonical.as_bytes().last().unwrap())
            .unwrap();
        assert_eq!(last & 3, 0, "{code}");
        assert_ne!(setup_code_new(), code);
    }

    fn generation_of(connection: &Connection, name: &str) -> String {
        connection
            .query_row(
                "SELECT generation FROM user WHERE name = ?1",
                [name],
                |row| row.get(0),
            )
            .unwrap()
    }

    /// The compare-and-sets the routes make: a setup only of the generation waiting, once; a new password only over the `auth` the request was checked with, of its generation.
    #[test]
    fn an_account_changes_only_as_it_stood_when_the_request_was_checked() {
        let dir = tempfile::tempdir().unwrap();
        let paths = ServerPaths::new(&dir.path().join("data"));
        user_add(&paths, "phone").unwrap();
        let connection = server_open(&paths).unwrap();
        let old = generation_of(&connection, "phone");
        user_reset(&paths, "phone").unwrap();
        let current = generation_of(&connection, "phone");
        let (hash, other) = (protocol_secret_hash("a"), protocol_secret_hash("b"));
        let set = |generation: &str| {
            account_ready_set(
                &connection,
                "phone",
                generation,
                &hash,
                b"w",
                &[0; 16],
                &[1; 16],
            )
            .unwrap()
        };
        assert!(!set(&old), "a generation since reset");
        assert!(set(&current));
        assert!(!set(&current), "set up already");
        let change = |generation: &str, from: &str, to: &str| {
            account_auth_set(&connection, "phone", generation, from, to, b"w2", &[2; 16]).unwrap()
        };
        assert!(!change(&old, &hash, &other), "a generation since reset");
        assert!(
            !change(&current, &other, &other),
            "an auth not the account's"
        );
        assert!(change(&current, &hash, &other));
        assert!(!change(&current, &hash, &other), "changed since");
        assert!(
            !account_auth_set(
                &connection,
                "tablet",
                &current,
                &other,
                &hash,
                b"w",
                &[2; 16]
            )
            .unwrap(),
            "no such user"
        );
    }

    #[test]
    fn a_setup_code_is_kept_as_the_hash_of_what_a_device_sends() {
        let code = setup_code_new();
        assert_eq!(
            setup_hash(&code),
            protocol_secret_hash(&shuhari_sync::protocol::protocol_setup_code_canonical(
                &code.to_uppercase()
            ))
        );
    }
}
