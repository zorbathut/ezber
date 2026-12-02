//! An Android app's stdout and stderr lead nowhere, so the app's `eprintln!` lines, startup failures included, would vanish: `logcat_stdio_redirect` sends both to logcat under the tag `shuhari`, a line at a time. (Tao sends them to logcat too, under `RustStdoutStderr`, but drops any line holding a NUL and lets liblog cut long ones short; this takes its place.)
//!
//! The reader never stops while anything can still write: a reader gone would leave the pipe to fill, after which every `eprintln!` blocks for good, possibly with the session's lock held. So it reads bytes rather than text (a line that is not UTF-8 is converted lossily, not refused), and a read that fails is reported and tried again.

/// The longest piece of a line one logcat entry carries, in bytes: liblog truncates an entry's message at a little over 4000 bytes, so a longer line goes as several entries.
pub const LOGCAT_PIECE_MAX: usize = 4000;

/// The lines read from the pipe so far, and the part of a line not yet ended.
#[derive(Debug, Default)]
pub struct LogcatLines {
    pending: Vec<u8>,
}

impl LogcatLines {
    /// Takes `bytes` as read, and gives `emit` each line they end, without its newline, as text: a line longer than `LOGCAT_PIECE_MAX` bytes as pieces cut at character boundaries, and a line not yet ended once that long as well, so nothing waits on a newline unboundedly. Bytes that are not UTF-8 become U+FFFD and a NUL becomes `\0`, as a log entry is a C string.
    pub fn push(&mut self, bytes: &[u8], mut emit: impl FnMut(&str)) {
        self.pending.extend_from_slice(bytes);
        let mut start = 0;
        while let Some(newline) = self.pending[start..].iter().position(|&b| b == b'\n') {
            let end = start + newline;
            logcat_pieces(&self.pending[start..end], &mut emit);
            start = end + 1;
        }
        // What remains holds no newline: send whole pieces of it now, keep the rest.
        while self.pending.len() - start > LOGCAT_PIECE_MAX {
            let cut = start + utf8_cut(&self.pending[start..], LOGCAT_PIECE_MAX);
            logcat_piece(&self.pending[start..cut], &mut emit);
            start = cut;
        }
        self.pending.drain(..start);
    }
}

/// Emits one line as pieces of at most `LOGCAT_PIECE_MAX` bytes; an empty line as one empty piece.
fn logcat_pieces(mut line: &[u8], emit: &mut impl FnMut(&str)) {
    loop {
        let cut = utf8_cut(line, LOGCAT_PIECE_MAX);
        logcat_piece(&line[..cut], emit);
        line = &line[cut..];
        if line.is_empty() {
            return;
        }
    }
}

fn logcat_piece(piece: &[u8], emit: &mut impl FnMut(&str)) {
    emit(&String::from_utf8_lossy(piece).replace('\0', "\\0"));
}

/// Where to cut `bytes` to keep at most `max` of them: `max`, moved back to the start of a UTF-8 character so none is split; `max` itself when no character starts in the last four bytes before it (they are not UTF-8 anyway).
fn utf8_cut(bytes: &[u8], max: usize) -> usize {
    if bytes.len() <= max {
        return bytes.len();
    }
    let continuation = |b: u8| b & 0b1100_0000 == 0b1000_0000;
    (max.saturating_sub(3)..=max)
        .rev()
        .find(|&cut| cut > 0 && !continuation(bytes[cut]))
        .unwrap_or(max)
}

#[cfg(target_os = "android")]
mod android {
    use std::ffi::{CString, c_char, c_int};
    use std::io::Read;
    use std::os::fd::FromRawFd;

    use super::LogcatLines;

    #[link(name = "log")]
    unsafe extern "C" {
        fn __android_log_write(priority: c_int, tag: *const c_char, text: *const c_char) -> c_int;
    }

    const ANDROID_LOG_INFO: c_int = 4;
    const ANDROID_LOG_ERROR: c_int = 6;

    /// Writes one entry, which must hold no NUL (`LogcatLines` replaces them).
    fn logcat_write(priority: c_int, text: &str) {
        let text = CString::new(text.replace('\0', "\\0")).expect("NULs replaced");
        // SAFETY: both pointers are to NUL-terminated strings that outlive the call.
        unsafe { __android_log_write(priority, c"shuhari".as_ptr(), text.as_ptr()) };
    }

    /// stdout and stderr sent to logcat, until `finish`.
    pub struct LogcatStdio {
        ended: std::sync::mpsc::Receiver<()>,
    }

    impl LogcatStdio {
        /// Points stdout and stderr at `/dev/null` and waits, at most `wait`, for the reader to log what was written before and end: the process is about to end without running exit handlers, which would not wait for it.
        pub fn finish(self, wait: std::time::Duration) {
            use std::io::Write;
            if let Err(error) = std::io::stdout().flush() {
                logcat_write(
                    ANDROID_LOG_ERROR,
                    &format!("shuhari: flushing stdout failed: {error}"),
                );
            }
            let null = c"/dev/null";
            // SAFETY: opening a path and `dup2` onto the process's own standard descriptors.
            unsafe {
                let fd = libc::open(null.as_ptr(), libc::O_WRONLY);
                if fd < 0
                    || libc::dup2(fd, libc::STDOUT_FILENO) < 0
                    || libc::dup2(fd, libc::STDERR_FILENO) < 0
                {
                    logcat_write(
                        ANDROID_LOG_ERROR,
                        &format!(
                            "shuhari: stdout and stderr cannot be closed at exit: {}",
                            std::io::Error::last_os_error()
                        ),
                    );
                }
                if fd >= 0 {
                    libc::close(fd);
                }
            }
            if self.ended.recv_timeout(wait).is_err() {
                logcat_write(
                    ANDROID_LOG_ERROR,
                    "shuhari: the log's reader had not ended at exit; the last lines may be missing",
                );
            }
        }
    }

    /// Points stdout and stderr at a pipe whose reader thread writes each line to logcat. Any step that fails is reported to logcat itself, and leaves the descriptors as they were; None then.
    pub fn logcat_stdio_redirect() -> Option<LogcatStdio> {
        let mut fds = [0 as c_int; 2];
        // SAFETY: `pipe` writes two descriptors into the array it is given.
        if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
            logcat_write(
                ANDROID_LOG_ERROR,
                &format!(
                    "shuhari: no pipe for stdout and stderr, which will not reach the log: {}",
                    std::io::Error::last_os_error()
                ),
            );
            return None;
        }
        let [read_fd, write_fd] = fds;
        let (ended_send, ended) = std::sync::mpsc::channel();
        // SAFETY: the read end is this file's alone from here on.
        let mut read = unsafe { std::fs::File::from_raw_fd(read_fd) };
        // The reader starts before anything writes to the pipe, so the pipe is never written without one.
        let reader = std::thread::Builder::new()
            .name("logcat".to_string())
            .spawn(move || {
                let mut lines = LogcatLines::default();
                let mut buffer = [0u8; 4096];
                loop {
                    match read.read(&mut buffer) {
                        // Every write end is closed (`LogcatStdio::finish`): nothing can block on the pipe any more.
                        Ok(0) => {
                            if !lines.pending.is_empty() {
                                lines.push(b"\n", |line| logcat_write(ANDROID_LOG_INFO, line));
                            }
                            // The receiver may be gone if `finish` gave up waiting; nothing is left to tell then.
                            let _ = ended_send.send(());
                            return;
                        }
                        Ok(count) => lines.push(&buffer[..count], |line| {
                            logcat_write(ANDROID_LOG_INFO, line)
                        }),
                        Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                        Err(error) => {
                            logcat_write(
                                ANDROID_LOG_ERROR,
                                &format!(
                                    "shuhari: reading stdout and stderr failed, trying again: {error}"
                                ),
                            );
                            std::thread::sleep(std::time::Duration::from_secs(1));
                        }
                    }
                }
            });
        if let Err(error) = reader {
            logcat_write(
                ANDROID_LOG_ERROR,
                &format!(
                    "shuhari: no thread to read stdout and stderr, which will not reach the log: {error}"
                ),
            );
            // SAFETY: closing the write end this function made; the read end was dropped with the closure.
            unsafe { libc::close(write_fd) };
            return None;
        }
        for (target, name) in [
            (libc::STDOUT_FILENO, "stdout"),
            (libc::STDERR_FILENO, "stderr"),
        ] {
            // SAFETY: `dup2` on descriptors this process owns.
            if unsafe { libc::dup2(write_fd, target) } < 0 {
                logcat_write(
                    ANDROID_LOG_ERROR,
                    &format!(
                        "shuhari: {name} cannot be sent to the log: {}",
                        std::io::Error::last_os_error()
                    ),
                );
            }
        }
        // SAFETY: the copies on 1 and 2 keep the pipe open.
        unsafe { libc::close(write_fd) };
        Some(LogcatStdio { ended })
    }
}

#[cfg(target_os = "android")]
pub use android::logcat_stdio_redirect;

#[cfg(test)]
mod tests {
    use super::*;

    fn pushed(lines: &mut LogcatLines, bytes: &[u8]) -> Vec<String> {
        let mut out = Vec::new();
        lines.push(bytes, |line| out.push(line.to_string()));
        out
    }

    #[test]
    fn lines_are_sent_whole_however_the_reads_cut_them() {
        let mut lines = LogcatLines::default();
        assert_eq!(
            pushed(&mut lines, b"shuhari: one\nshuhari: tw"),
            ["shuhari: one"]
        );
        assert_eq!(pushed(&mut lines, b"o\n\nthree"), ["shuhari: two", ""]);
        assert_eq!(pushed(&mut lines, b"\n"), ["three"]);
        assert!(pushed(&mut lines, b"").is_empty());
    }

    #[test]
    fn a_line_that_is_not_utf8_or_holds_a_nul_is_sent_converted_and_the_next_still_arrives() {
        let mut lines = LogcatLines::default();
        assert_eq!(
            pushed(&mut lines, b"bad \xff\xfe byte\nnul \0 here\nnext\n"),
            ["bad \u{fffd}\u{fffd} byte", "nul \\0 here", "next"]
        );
    }

    #[test]
    fn a_long_line_goes_as_pieces_cut_between_characters() {
        let mut lines = LogcatLines::default();
        // Two-byte characters after one ASCII byte: a cut at the limit would fall inside one.
        let line = format!("a{}", "ç".repeat(LOGCAT_PIECE_MAX));
        let out = pushed(&mut lines, format!("{line}\n").as_bytes());
        assert!(out.len() > 2, "{}", out.len());
        assert!(
            out.iter()
                .all(|piece| piece.len() <= LOGCAT_PIECE_MAX && !piece.contains('\u{fffd}'))
        );
        assert_eq!(out.concat(), line);
    }

    #[test]
    fn a_line_never_ended_is_sent_in_pieces_once_long_enough() {
        let mut lines = LogcatLines::default();
        assert!(pushed(&mut lines, &[b'x'; LOGCAT_PIECE_MAX]).is_empty());
        let out = pushed(&mut lines, b"yz");
        assert_eq!(out, ["x".repeat(LOGCAT_PIECE_MAX)]);
        assert_eq!(pushed(&mut lines, b"\n"), ["yz"]);
    }
}
