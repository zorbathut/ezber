//! Where the app keeps its data. A development build never touches the real data directory: it refuses to start unless `EZBER_DATA_DIR` names one, and refuses one that is the real directory under another name. A release build uses `EZBER_DATA_DIR` if it is set and otherwise the real directory, where the store creates itself by its own rules on first start:
//!
//! - On Linux (and any Unix but Android) the XDG data directory, `$XDG_DATA_HOME/ezber` (by default `~/.local/share/ezber`).
//! - On Windows `<Local AppData>\ezber-store`, the folder found by asking the system for the user's Local AppData (`win32::known_folder`), not by `%LOCALAPPDATA%`. Not `%LOCALAPPDATA%\Shuhari`, which is where the per-user installer puts the app itself (and where its updates and uninstaller work), nor Tauri's app data folder named by the identifier, which the uninstaller offers to delete; and not under the roaming `%APPDATA%`, which a domain may copy to other machines, where the copy would carry this device's id and sync credentials and sync as this device. Windows compares names without regard to case, and so does the development build's check.
//!
//! On Android the store is in the app's private directory instead (`run_android` in `lib.rs`).

use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

use crate::dto::{ErrorKind, ErrorReport};

pub const DATA_DIR_ENV: &str = "EZBER_DATA_DIR";

/// The store's folder under the user's Local AppData on Windows.
pub const DATA_DIR_WINDOWS: &str = "ezber-store";

/// The environment the data directory (and the Anki collection the import suggests) is resolved from: the variables everywhere, and on Windows the user's known folders.
#[derive(Clone, Debug, Default)]
pub struct DataDirEnv {
    pub shuhari_data_dir: Option<OsString>,
    pub xdg_data_home: Option<OsString>,
    pub home: Option<OsString>,
    /// The user's Local AppData (Windows only); None elsewhere, or when the system does not say.
    pub local_app_data: Option<PathBuf>,
    /// The user's roaming AppData (Windows only), where Anki keeps its profiles there; None elsewhere, or when the system does not say.
    pub roaming_app_data: Option<PathBuf>,
}

impl DataDirEnv {
    pub fn current() -> DataDirEnv {
        #[cfg(windows)]
        let (local_app_data, roaming_app_data) = {
            use crate::win32::{KnownFolder, known_folder};
            let known = |folder| match known_folder(folder) {
                Ok(path) => Some(path),
                Err(error) => {
                    eprintln!("shuhari: the system does not say where {folder:?} is: {error}");
                    None
                }
            };
            (
                known(KnownFolder::LocalAppData),
                known(KnownFolder::RoamingAppData),
            )
        };
        #[cfg(not(windows))]
        let (local_app_data, roaming_app_data) = (None, None);
        DataDirEnv {
            shuhari_data_dir: std::env::var_os(DATA_DIR_ENV),
            xdg_data_home: std::env::var_os("XDG_DATA_HOME"),
            home: std::env::var_os("HOME"),
            local_app_data,
            roaming_app_data,
        }
    }
}

/// An absolute path from a variable; None when unset or empty. A relative value is refused for `EZBER_DATA_DIR` by the caller; XDG says to ignore one.
#[cfg(not(windows))]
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
        .shuhari_data_dir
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
#[cfg(windows)]
fn data_dir_real(env: &DataDirEnv) -> Result<PathBuf, ErrorReport> {
    env.local_app_data
        .as_ref()
        .filter(|local| local.is_absolute())
        .map(|local| local.join(DATA_DIR_WINDOWS))
        .ok_or_else(|| {
            ErrorReport::app(
                ErrorKind::User,
                "data-dir-unknown",
                format!("cannot tell where the data directory is: the system does not say where the user's Local AppData folder is; set {DATA_DIR_ENV}"),
            )
        })
}

/// The directory a release build uses when `EZBER_DATA_DIR` is not set.
#[cfg(not(windows))]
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

/// A path made absolute as the system would read it (`std::path::absolute`: on Windows that drops trailing dots and spaces from names, which Windows ignores), with its longest existing part then resolved (symbolic links, `.` and `..`) and the rest appended as given.
fn path_resolved(path: &Path) -> PathBuf {
    // Fails only for an empty path; both paths compared are absolute.
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    for ancestor in path.ancestors() {
        if let Ok(resolved) = std::fs::canonicalize(ancestor) {
            let rest = path.strip_prefix(ancestor).unwrap_or(Path::new(""));
            return rest
                .components()
                .filter(|part| *part != Component::CurDir)
                .fold(resolved, |path, part| path.join(part));
        }
    }
    path
}

/// Whether two resolved paths name the same place: on Windows without regard to case, as its filesystems compare names (the part of a path that does not exist yet is kept as given, in whatever case).
fn path_same(a: &Path, b: &Path) -> bool {
    if cfg!(windows) {
        a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
    } else {
        a == b
    }
}

/// Refuses, for a development build, a directory that is the real one under another name.
fn data_dir_not_real(env: &DataDirEnv, given: &Path) -> Result<(), ErrorReport> {
    // Without HOME or XDG_DATA_HOME (on Windows, the known folder) there is no real directory to collide with.
    let Ok(real) = data_dir_real(env) else {
        return Ok(());
    };
    if path_same(&path_resolved(given), &path_resolved(&real)) {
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

    #[cfg(not(windows))]
    fn env(shuhari: Option<&str>, xdg: Option<&str>, home: Option<&str>) -> DataDirEnv {
        DataDirEnv {
            shuhari_data_dir: shuhari.map(OsString::from),
            xdg_data_home: xdg.map(OsString::from),
            home: home.map(OsString::from),
            ..DataDirEnv::default()
        }
    }

    #[cfg(windows)]
    fn env_windows(shuhari: Option<&str>, local: Option<&Path>) -> DataDirEnv {
        DataDirEnv {
            shuhari_data_dir: shuhari.map(OsString::from),
            // Read on Unix only: never the real directory on Windows.
            xdg_data_home: Some(OsString::from(r"C:\xdg")),
            home: Some(OsString::from(r"C:\home")),
            local_app_data: local.map(Path::to_path_buf),
            roaming_app_data: None,
        }
    }

    fn refused(result: Result<PathBuf, ErrorReport>) -> ErrorReport {
        let error = result.expect_err("refused");
        assert_eq!(error.kind, ErrorKind::User, "{error:?}");
        assert!(error.message.contains(DATA_DIR_ENV), "{error:?}");
        error
    }

    #[cfg(not(windows))]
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

    #[cfg(unix)]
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
            refused(data_dir_current(&DataDirEnv {
                home: Some("/home/u".into()),
                local_app_data: Some(r"C:\Users\u\AppData\Local".into()),
                ..DataDirEnv::default()
            }))
            .code,
            "data-dir-required"
        );
    }

    #[cfg(not(windows))]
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

    #[cfg(windows)]
    #[test]
    fn on_windows_a_release_build_uses_the_variable_then_the_local_app_data_known_folder() {
        let local = Path::new(r"C:\Users\u\AppData\Local");
        assert_eq!(
            data_dir_resolve(&env_windows(Some(r"D:\d"), Some(local)), false).unwrap(),
            PathBuf::from(r"D:\d")
        );
        assert_eq!(
            refused(data_dir_resolve(
                &env_windows(Some("d"), Some(local)),
                false
            ))
            .code,
            "data-dir-not-absolute"
        );
        assert_eq!(
            data_dir_resolve(&env_windows(None, Some(local)), false).unwrap(),
            local.join("ezber-store")
        );
        assert_eq!(
            refused(data_dir_resolve(&env_windows(None, None), false)).code,
            "data-dir-unknown"
        );
        assert_eq!(
            refused(data_dir_resolve(
                &env_windows(None, Some(Path::new("Local"))),
                false
            ))
            .code,
            "data-dir-unknown"
        );
    }

    #[cfg(windows)]
    #[test]
    fn on_windows_a_development_build_refuses_the_real_data_dir_in_any_case() {
        let root = tempfile::tempdir().unwrap();
        let local = root.path().join("Local");
        std::fs::create_dir_all(&local).unwrap();
        assert_eq!(
            refused(data_dir_resolve(&env_windows(None, Some(&local)), true)).code,
            "data-dir-required"
        );
        let real_named = |name: &str| {
            let given = root.path().join(name);
            refused(data_dir_resolve(
                &env_windows(Some(given.to_str().unwrap()), Some(&local)),
                true,
            ))
            .code
        };
        // Before the store exists, and after.
        for _ in 0..2 {
            for name in [
                r"Local\ezber-store",
                r"LOCAL\EZBER-STORE",
                r"local\.\Ezber-Store",
                r"Local\ezber-store\",
                r"Local\ezber-store.",
                r"Local\ezber-store ",
                r"Local\ezber-store. .",
            ] {
                assert_eq!(real_named(name), "data-dir-real", "{name}");
            }
            std::fs::create_dir_all(local.join("ezber-store")).unwrap();
        }
        let scratch = root.path().join("scratch");
        assert_eq!(
            data_dir_resolve(
                &env_windows(Some(scratch.to_str().unwrap()), Some(&local)),
                true
            )
            .unwrap(),
            scratch
        );
    }
}
