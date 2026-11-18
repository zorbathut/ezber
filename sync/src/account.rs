//! Joining an account from a device, and changing its password: the only steps that take the password, which is stretched here (`crypt::password_keys`) and never sent. The device that completes an account's setup makes its key; every other signs in and is given the key wrapped under the password's key.

use base64::Engine;
use zeroize::Zeroizing;

use crate::config::{SyncConfig, sync_server_url_check, sync_user_check};
use crate::crypt::{MasterKey, PasswordKeys, bytes_equal_constant_time, password_keys};
use crate::http::HttpTransport;
use crate::protocol::{
    ProtocolAccountSetup, ProtocolPasswordChange, protocol_secret_hash,
    protocol_setup_code_canonical,
};
use crate::remote::SyncError;
use crate::transport::SyncTransport;

/// The shortest password a device takes when one is chosen: whoever holds the server's data can try passwords against the wrapped key at the stretching's pace, so it must be too long to guess. **[guess]**
pub const ACCOUNT_PASSWORD_LEN_MIN: usize = 12;

/// Refuses a password too short to keep guessers out, or one of more than one line (which no password file or form gives).
pub fn account_password_check(password: &str) -> Result<(), SyncError> {
    if password.contains(['\n', '\r']) {
        return Err(SyncError::Config {
            detail: "a password is one line".to_string(),
        });
    }
    if password.chars().count() < ACCOUNT_PASSWORD_LEN_MIN {
        return Err(SyncError::Config {
            detail: format!(
                "a password must be at least {ACCOUNT_PASSWORD_LEN_MIN} characters; whoever holds the server's data can try passwords, so use a long random one (`openssl rand -base64 18`, say)"
            ),
        });
    }
    Ok(())
}

/// How a device joined its account (`account_join`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccountJoined {
    /// It set the account up with the setup code: the first device.
    SetUp,
    /// It signed in with the password.
    SignedIn,
    /// The setup code was not taken (used already: by another device, or by this one's earlier attempt whose answer was lost), and the password signed in.
    SignedInCodeRefused,
}

fn base64_encode(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

/// Joins the account `user` on the server at `server_url`: with `setup_code`, sets it up with a new key under `password` (chosen now, so checked by `account_password_check`), and if the code is not taken, signs in with the password instead; without, signs in. The settings to write, and how it went. Stretching the password takes about a second on a phone.
pub fn account_join(
    server_url: &str,
    user: &str,
    password: &str,
    setup_code: Option<&str>,
) -> Result<(SyncConfig, AccountJoined), SyncError> {
    sync_server_url_check(server_url)?;
    sync_user_check(user)?;
    if password.is_empty() {
        return Err(SyncError::Config {
            detail: "the password is empty".to_string(),
        });
    }
    if setup_code.is_some() {
        account_password_check(password)?;
    }
    let keys = password_keys(user, password);
    let Some(code) = setup_code else {
        let master_key = account_sign_in(server_url, user, &keys).map_err(|error| match error {
            SyncError::CredentialsRefused => SyncError::Config {
                detail: "the server did not take this user name and password: the password is wrong, or the account is not set up yet (its first device sets it up with the setup code)".to_string(),
            },
            other => other,
        })?;
        return Ok((
            SyncConfig::new(server_url, user, &keys, &master_key)?,
            AccountJoined::SignedIn,
        ));
    };
    let master_key = MasterKey::random();
    let setup = ProtocolAccountSetup {
        auth_hash: protocol_secret_hash(&keys.auth_text()),
        wrapped_mk: base64_encode(&master_key.wrap(&keys.kek, user)),
        key_check: hex::encode(master_key.keys().check),
    };
    let code = Zeroizing::new(protocol_setup_code_canonical(code));
    if HttpTransport::new(server_url, user, &code)?.account_setup(&setup)? {
        return Ok((
            SyncConfig::new(server_url, user, &keys, &master_key)?,
            AccountJoined::SetUp,
        ));
    }
    let master_key = account_sign_in(server_url, user, &keys).map_err(|error| match error {
        SyncError::CredentialsRefused => SyncError::Config {
            detail: "the server took neither the setup code (it is wrong, or was used already) nor this password (it is not the one the account was set up with)".to_string(),
        },
        other => other,
    })?;
    Ok((
        SyncConfig::new(server_url, user, &keys, &master_key)?,
        AccountJoined::SignedInCodeRefused,
    ))
}

/// Signs in with `keys` and opens the account's key the server gives.
fn account_sign_in(
    server_url: &str,
    user: &str,
    keys: &PasswordKeys,
) -> Result<MasterKey, SyncError> {
    let account = HttpTransport::new(server_url, user, &keys.auth_text())?.account_get()?;
    let damaged = |what: &str| SyncError::Remote {
        detail: format!("the server's copy of the account's key {what}: its data is damaged"),
    };
    let wrapped = base64::engine::general_purpose::STANDARD
        .decode(&account.wrapped_mk)
        .map_err(|_| damaged("is not base64"))?;
    // The password signed in, so the key it stretched to opens the account's key, unless the server's copy was altered.
    let master_key = MasterKey::unwrap(&keys.kek, user, &wrapped)
        .map_err(|_| damaged("does not open with this password"))?;
    let check = hex::decode(&account.key_check)
        .map_err(|_| damaged("has a key check that is not hexadecimal"))?;
    if !bytes_equal_constant_time(&check, &master_key.keys().check) {
        return Err(damaged("does not match its key check"));
    }
    Ok(master_key)
}

/// Gives the account a new password, from a device set up with `config`: the same key, wrapped under the new password's key. The settings to write in place of `config`. Every other device's `auth` is refused from then on, until it is given the new password.
pub fn account_password_change(
    config: &SyncConfig,
    new_password: &str,
) -> Result<SyncConfig, SyncError> {
    account_password_check(new_password)?;
    let keys = password_keys(&config.user, new_password);
    let master_key = config.master_key();
    let check = master_key.keys().check;
    let mut transport = HttpTransport::new(&config.server_url, &config.user, &config.auth)?;
    // Asked first so that a key no longer the account's is told as such; the server refuses one all the same.
    if !bytes_equal_constant_time(&transport.info()?.key_check, &check) {
        return Err(SyncError::KeyMismatch);
    }
    transport.password_change(&ProtocolPasswordChange {
        auth_hash: protocol_secret_hash(&keys.auth_text()),
        wrapped_mk: base64_encode(&master_key.wrap(&keys.kek, &config.user)),
        key_check: hex::encode(check),
    })?;
    SyncConfig::new(&config.server_url, &config.user, &keys, &master_key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_password_chosen_is_one_line_and_long_enough() {
        for password in [
            "",
            "short",
            "eleven char",
            "twelve chars\nmore",
            "twelve chars\r",
        ] {
            assert!(account_password_check(password).is_err(), "{password:?}");
        }
        for password in ["twelve chars", " spaces  at the ends ", "ünïcödé-twelve"] {
            assert!(account_password_check(password).is_ok(), "{password:?}");
        }
    }
}
