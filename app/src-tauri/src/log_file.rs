//! A Windows release build has no console (`windows_subsystem = "windows"` in `main.rs`), so what the app writes to stdout and stderr, its `eprintln!` lines and a panic's message among them, would vanish: `log_file_redirect` appends both to `<Local AppData>\shuhari-logs\app.log`. That covers whatever Rust code in this process writes through the standard library's handles. It does not cover a C library writing through its own C runtime's stdio, which took its handles when it started, nor WebView2, which runs in processes of its own.
//!
//! **One file, appended to.** Every run appends, each starting with a line that names it, and the file is opened shared, so a second launch's lines (a second launch stops at the store's lock) follow the first's rather than displacing them. Once the file is over `LOG_FILE_ROTATE_BYTES` at a start, it becomes `app.previous.log`, replacing the one before: a rename of a live file happens only then, and an instance still writing to it goes on writing to the renamed file.
//!
//! **Where.** The folder is beside the store's real folder (`data_dir`), not in it: the store refuses to be created in a folder that is not empty, and a log is not the store's data. It stays there whatever `SHUHARI_DATA_DIR` names, so a release build pointed at another store logs to the same file.

use std::fs::File;
use std::path::Path;

/// The logs' folder under the user's Local AppData.
#[cfg(windows)]
pub const LOG_DIR: &str = "shuhari-logs";

/// The log.
pub const LOG_FILE: &str = "app.log";

/// The log as it was when it last grew too long.
pub const LOG_FILE_PREVIOUS: &str = "app.previous.log";

/// How long the log grows before a start moves it aside.
#[cfg(windows)]
pub const LOG_FILE_ROTATE_BYTES: u64 = 5 * 1024 * 1024;

/// Creates `dir` if it is missing, moves `LOG_FILE` aside as `LOG_FILE_PREVIOUS` (replacing the one before) if it is longer than `rotate_over` bytes, and opens `LOG_FILE` for appending. When the log cannot be moved aside, it is appended to all the same and the error comes back beside the file, to be written to it.
pub fn log_file_open(
    dir: &Path,
    rotate_over: u64,
) -> std::io::Result<(File, Option<std::io::Error>)> {
    std::fs::create_dir_all(dir)?;
    let current = dir.join(LOG_FILE);
    let rotated = match std::fs::metadata(&current) {
        Ok(metadata) if metadata.len() > rotate_over => {
            std::fs::rename(&current, dir.join(LOG_FILE_PREVIOUS)).err()
        }
        Ok(_) => None,
        // The first run.
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => Some(error),
    };
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&current)?;
    Ok((file, rotated))
}

/// Points stdout and stderr at the log file. What fails is reported to the debugger's output (`win32::debug_output`), the one place left, and the app runs on without a log.
#[cfg(windows)]
pub fn log_file_redirect() {
    use crate::win32::{KnownFolder, debug_output, known_folder, std_handles_set};
    let opened = known_folder(KnownFolder::LocalAppData)
        .and_then(|local| log_file_open(&local.join(LOG_DIR), LOG_FILE_ROTATE_BYTES));
    let rotated = match opened.and_then(|(file, rotated)| std_handles_set(file).map(|()| rotated)) {
        Ok(rotated) => rotated,
        Err(error) => {
            debug_output(&format!(
                "shuhari: no log file; stdout and stderr go nowhere: {error}"
            ));
            return;
        }
    };
    eprintln!(
        "shuhari: starting, process {}, version {}, build {}",
        std::process::id(),
        env!("CARGO_PKG_VERSION"),
        option_env!("SHUHARI_BUILD_ID").unwrap_or("unnamed"),
    );
    if let Some(error) = rotated {
        eprintln!(
            "shuhari: the log could not be moved aside as {LOG_FILE_PREVIOUS}, and grows on: {error}"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn read(dir: &Path, name: &str) -> String {
        std::fs::read_to_string(dir.join(name)).unwrap()
    }

    fn names(dir: &Path) -> Vec<std::ffi::OsString> {
        let mut names: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn runs_append_to_one_log_until_it_is_too_long_then_it_is_moved_aside_once() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("logs");
        let run = |line: &str| {
            let (mut file, rotated) = log_file_open(&dir, 10).unwrap();
            assert!(rotated.is_none(), "{rotated:?}");
            writeln!(file, "{line}").unwrap();
        };
        run("first");
        run("second");
        assert_eq!(read(&dir, LOG_FILE), "first\nsecond\n");
        assert_eq!(names(&dir), [LOG_FILE]);
        run("third");
        assert_eq!(read(&dir, LOG_FILE), "third\n");
        assert_eq!(read(&dir, LOG_FILE_PREVIOUS), "first\nsecond\n");
        run("fourth");
        assert_eq!(read(&dir, LOG_FILE), "third\nfourth\n");
        run("fifth");
        assert_eq!(read(&dir, LOG_FILE), "fifth\n");
        assert_eq!(read(&dir, LOG_FILE_PREVIOUS), "third\nfourth\n");
        assert_eq!(names(&dir), [LOG_FILE, LOG_FILE_PREVIOUS]);
    }

    #[test]
    fn a_second_instance_appends_to_the_log_the_first_still_writes() {
        let root = tempfile::tempdir().unwrap();
        let (mut first, _) = log_file_open(root.path(), 1000).unwrap();
        writeln!(first, "first starts").unwrap();
        let (mut second, _) = log_file_open(root.path(), 1000).unwrap();
        writeln!(second, "second starts").unwrap();
        writeln!(first, "first goes on").unwrap();
        assert_eq!(
            read(root.path(), LOG_FILE),
            "first starts\nsecond starts\nfirst goes on\n"
        );
    }
}
