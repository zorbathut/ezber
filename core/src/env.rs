//! The seams through which the outside world reaches the core: time and randomness; and the check every program makes of its environment variables at start (`env_retired_check`).

use std::ffi::OsString;

use crate::error::{Error, ErrorUser};

/// The prefix of the environment variables the programs read.
const ENV_PREFIX: &str = "SHUHARI_";

/// The prefix the programs' environment variables had before the rename from Ezber. Every variable so named is refused at start, not ignored: an ignored `EZBER_DATA_DIR` would open the real store, which a release build syncs.
const ENV_PREFIX_RETIRED: &str = "EZBER_";

/// Refuses an environment (the names of its variables, as `std::env::vars_os` gives them) that sets any variable named with `ENV_PREFIX_RETIRED`, naming the first by name and the variable that replaces it.
pub fn env_retired_check(names: impl IntoIterator<Item = OsString>) -> Result<(), Error> {
    let mut retired: Vec<String> = names
        .into_iter()
        .filter(|name| {
            name.as_encoded_bytes()
                .starts_with(ENV_PREFIX_RETIRED.as_bytes())
        })
        .map(|name| name.to_string_lossy().into_owned())
        .collect();
    retired.sort();
    match retired.into_iter().next() {
        None => Ok(()),
        Some(name) => Err(ErrorUser::EnvRetired {
            replacement: format!("{ENV_PREFIX}{}", &name[ENV_PREFIX_RETIRED.len()..]),
            name,
        }
        .into()),
    }
}

/// A point in time as the user's device saw it: Unix milliseconds and the local offset from UTC then.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Moment {
    pub time_ms: i64,
    pub utc_offset_minutes: i32,
}

pub trait Clock: Send {
    fn now(&mut self) -> Moment;
}

pub trait Random: Send {
    fn bytes_16(&mut self) -> [u8; 16];
}

/// A random 128-bit identifier as UUID text (version 4 layout, so the text is a well-formed UUID).
pub(crate) fn random_id(random: &mut dyn Random) -> String {
    uuid::Builder::from_random_bytes(random.bytes_16())
        .into_uuid()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_variable_of_the_name_before_the_rename_is_refused_naming_its_replacement() {
        let names = |names: &[&str]| names.iter().map(OsString::from).collect::<Vec<_>>();
        assert!(env_retired_check(names(&["HOME", "SHUHARI_DATA_DIR", "XEZBER_X"])).is_ok());
        let Err(Error::User(ErrorUser::EnvRetired { name, replacement })) =
            env_retired_check(names(&["HOME", "EZBER_SYNC_ALLOW", "EZBER_DATA_DIR"]))
        else {
            panic!("refused");
        };
        assert_eq!(
            (name.as_str(), replacement.as_str()),
            ("EZBER_DATA_DIR", "SHUHARI_DATA_DIR")
        );
    }
}
