//! Where the app keeps its data. A development build never touches the real data directory: it refuses to start unless `EZBER_DATA_DIR` names one. A release build uses `EZBER_DATA_DIR` if it is set and otherwise the XDG data directory, `$XDG_DATA_HOME/ezber` (by default `~/.local/share/ezber`), where the store creates itself by its own rules on first start.
//!
//! The XDG rules are Linux's. On Android the store is in the app's private directory instead (`run_android` in `lib.rs`); other platforms are not supported yet (see `media_scheme` for the other place that says so).

use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

use crate::dto::{ErrorKind, ErrorReport};

pub const DATA_DIR_ENV: &str = "EZBER_DATA_DIR";

/// The environment the data directory is resolved from.
#[derive(Clone, Debug, Default)]
pub struct DataDirEnv {
    pub ezber_data_dir: Option<OsString>,
    pub xdg_data_home: Option<OsString>,
    pub home: Option<OsString>,
}

impl DataDirEnv {
    pub fn current() -> DataDirEnv {
        DataDirEnv {
            ezber_data_dir: std::env::var_os(DATA_DIR_ENV),
            xdg_data_home: std::env::var_os("XDG_DATA_HOME"),
            home: std::env::var_os("HOME"),
        }
    }
}

/// An absolute path from a variable; None when unset or empty. A relative value is refused for `EZBER_DATA_DIR` by the caller; XDG says to ignore one.
fn path_absolute(value: &Option<OsString>) -> Option<PathBuf> {
    value
        .as_ref()
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}

/// The data directory for a development (`debug`) or release build.
pub fn data_dir_resolve(env: &DataDirEnv, debug: bool) -> Result<PathBuf, ErrorReport> {
    let given = env
        .ezber_data_dir
        .as_ref()
        .filter(|value| !value.is_empty());
    match given {
        Some(value) if PathBuf::from(value).is_absolute() => {
            let given = PathBuf::from(value);
            if debug {
                data_dir_not_real(env, &given)?;
            }
            Ok(given)
        }
        Some(value) => Err(ErrorReport::app(
            ErrorKind::User,
            "data-dir-not-absolute",
            format!(
                "{DATA_DIR_ENV} must be an absolute path, got {}",
                PathBuf::from(value).display()
            ),
        )),
        None if debug => Err(ErrorReport::app(
            ErrorKind::User,
            "data-dir-required",
            format!(
                "this is a development build: set {DATA_DIR_ENV} to the absolute path of a scratch data directory. A development build never uses the real one."
            ),
        )),
        None => data_dir_real(env),
    }
}

/// The directory a release build uses when `EZBER_DATA_DIR` is not set.
fn data_dir_real(env: &DataDirEnv) -> Result<PathBuf, ErrorReport> {
    if let Some(xdg) = path_absolute(&env.xdg_data_home) {
        return Ok(xdg.join("ezber"));
    }
    path_absolute(&env.home).map(|home| home.join(".local/share/ezber")).ok_or_else(|| {
        ErrorReport::app(
            ErrorKind::User,
            "data-dir-unknown",
            format!("cannot tell where the data directory is: neither XDG_DATA_HOME nor HOME is an absolute path; set {DATA_DIR_ENV}"),
        )
    })
}

/// A path with its longest existing part resolved (symbolic links, `.` and `..`) and the rest appended as given.
fn path_resolved(path: &Path) -> PathBuf {
    for ancestor in path.ancestors() {
        if let Ok(resolved) = std::fs::canonicalize(ancestor) {
            let rest = path.strip_prefix(ancestor).unwrap_or(Path::new(""));
            return rest
                .components()
                .filter(|part| *part != Component::CurDir)
                .fold(resolved, |path, part| path.join(part));
        }
    }
    path.to_path_buf()
}

/// Refuses, for a development build, a directory that is the real one under another name.
fn data_dir_not_real(env: &DataDirEnv, given: &Path) -> Result<(), ErrorReport> {
    // Without HOME or XDG_DATA_HOME there is no real directory to collide with.
    let Ok(real) = data_dir_real(env) else {
        return Ok(());
    };
    if path_resolved(given) == path_resolved(&real) {
        return Err(ErrorReport::app(
            ErrorKind::User,
            "data-dir-real",
            format!(
                "{DATA_DIR_ENV} names the real data directory ({}); a development build needs a scratch directory",
                real.display()
            ),
        ));
    }
    Ok(())
}

/// The data directory for this build.
pub fn data_dir_current(env: &DataDirEnv) -> Result<PathBuf, ErrorReport> {
    data_dir_resolve(env, cfg!(debug_assertions))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(ezber: Option<&str>, xdg: Option<&str>, home: Option<&str>) -> DataDirEnv {
        DataDirEnv {
            ezber_data_dir: ezber.map(OsString::from),
            xdg_data_home: xdg.map(OsString::from),
            home: home.map(OsString::from),
        }
    }

    fn refused(result: Result<PathBuf, ErrorReport>) -> ErrorReport {
        let error = result.expect_err("refused");
        assert_eq!(error.kind, ErrorKind::User, "{error:?}");
        assert!(error.message.contains(DATA_DIR_ENV), "{error:?}");
        error
    }

    #[test]
    fn a_development_build_needs_an_absolute_data_dir_and_never_uses_the_real_one() {
        let real = env(None, Some("/home/u/.local/share"), Some("/home/u"));
        assert_eq!(
            refused(data_dir_resolve(&real, true)).code,
            "data-dir-required"
        );
        assert_eq!(
            refused(data_dir_resolve(
                &env(Some(""), None, Some("/home/u")),
                true
            ))
            .code,
            "data-dir-required"
        );
        assert_eq!(
            refused(data_dir_resolve(
                &env(Some("scratch/data"), None, Some("/home/u")),
                true
            ))
            .code,
            "data-dir-not-absolute"
        );
        assert_eq!(
            data_dir_resolve(
                &env(
                    Some("/tmp/x/data"),
                    Some("/home/u/.local/share"),
                    Some("/home/u")
                ),
                true
            )
            .unwrap(),
            PathBuf::from("/tmp/x/data")
        );
    }

    #[test]
    fn a_development_build_refuses_the_real_data_dir_however_it_is_named() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path().join("home");
        let real = home.join(".local/share/ezber");
        std::fs::create_dir_all(&real).unwrap();
        let link = root.path().join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let home_text = home.to_str().unwrap();
        for given in [
            real.clone(),
            link.clone(),
            home.join(".local/share/./ezber"),
            home.join(".local/share/ezber/"),
        ] {
            let error = refused(data_dir_resolve(
                &env(Some(given.to_str().unwrap()), None, Some(home_text)),
                true,
            ));
            assert_eq!(error.code, "data-dir-real", "{}", given.display());
        }
        let xdg = root.path().join("xdg");
        std::fs::create_dir_all(xdg.join("ezber")).unwrap();
        let error = refused(data_dir_resolve(
            &env(
                Some(xdg.join("ezber").to_str().unwrap()),
                Some(xdg.to_str().unwrap()),
                Some(home_text),
            ),
            true,
        ));
        assert_eq!(error.code, "data-dir-real");
        let scratch = root.path().join("scratch");
        assert_eq!(
            data_dir_resolve(
                &env(Some(scratch.to_str().unwrap()), None, Some(home_text)),
                true
            )
            .unwrap(),
            scratch
        );
    }

    #[cfg(debug_assertions)]
    #[test]
    fn this_build_is_a_development_build_and_refuses_without_the_variable() {
        assert_eq!(
            refused(data_dir_current(&env(None, None, Some("/home/u")))).code,
            "data-dir-required"
        );
    }

    #[test]
    fn a_release_build_uses_the_variable_then_xdg_then_home() {
        assert_eq!(
            data_dir_resolve(&env(Some("/d"), Some("/x"), Some("/h")), false).unwrap(),
            PathBuf::from("/d")
        );
        assert_eq!(
            refused(data_dir_resolve(
                &env(Some("d"), Some("/x"), Some("/h")),
                false
            ))
            .code,
            "data-dir-not-absolute"
        );
        assert_eq!(
            data_dir_resolve(&env(None, Some("/x"), Some("/h")), false).unwrap(),
            PathBuf::from("/x/ezber")
        );
        assert_eq!(
            data_dir_resolve(&env(None, Some("relative"), Some("/h")), false).unwrap(),
            PathBuf::from("/h/.local/share/ezber")
        );
        assert_eq!(
            data_dir_resolve(&env(None, Some(""), Some("/h")), false).unwrap(),
            PathBuf::from("/h/.local/share/ezber")
        );
        assert_eq!(
            refused(data_dir_resolve(&env(None, None, None), false)).code,
            "data-dir-unknown"
        );
        assert_eq!(
            refused(data_dir_resolve(&env(None, None, Some("h")), false)).code,
            "data-dir-unknown"
        );
    }
}
