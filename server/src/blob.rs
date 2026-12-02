//! The blobs: every user's sealed files together, `blobs/<id>`, each named by the hash of its bytes (`crypt::blob_id`), so that a blob two users send alike (a media file, sealed under a key made from its content) is kept once. Only ciphertext reaches the disk, and any user may read any blob: without the key a user's link holds, it is no use.
//!
//! A blob's modification time is the UTC midnight of the day it was last used (stored, asked after or fetched), so that it tells days only. When the server starts, blobs unused for more than `SERVER_BLOB_UNUSED_MAX_DAYS` before the newest use of any (or before today, if that is earlier) are deleted (`blobs_expire`); a device sends again, at its next round, a file whose blob has gone.

use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use shuhari_sync::crypt::blob_id_valid;

use crate::{ServerError, ServerPaths, io_error};

/// How long a blob may go unused before it is deleted, counted back from the newest use of any blob rather than from now: a start after a long outage, or on data restored from an old copy, must not delete everything. **[guess]** A device sends every file its events need at each round, so a blob in use is never this old.
pub const SERVER_BLOB_UNUSED_MAX_DAYS: i64 = 365;

const DAY_SECS: u64 = 86_400;

/// The UTC day `time` falls on, counted from 1970-01-01.
pub(crate) fn day_of(time: SystemTime) -> i64 {
    match time.duration_since(UNIX_EPOCH) {
        Ok(since) => (since.as_secs() / DAY_SECS) as i64,
        Err(before) => -(before.duration().as_secs().div_ceil(DAY_SECS) as i64),
    }
}

/// The UTC midnight that starts `day`.
pub(crate) fn day_start(day: i64) -> SystemTime {
    let secs = Duration::from_secs(day.unsigned_abs() * DAY_SECS);
    if day >= 0 {
        UNIX_EPOCH + secs
    } else {
        UNIX_EPOCH - secs
    }
}

/// Today's UTC midnight, the time a blob used today carries.
pub(crate) fn today_start() -> SystemTime {
    day_start(day_of(SystemTime::now()))
}

/// Marks the blob at `path` used today: its time is set to today's midnight unless it is of today already. One of a later day (a clock that ran ahead, or a time set by hand) is set back too, so that it stops holding up the others' expiry (`blobs_expire`).
pub(crate) fn blob_used(path: &Path) -> Result<(), ServerError> {
    // Opened for writing: Windows sets a file's times (`SetFileTime`) only through a handle that may write its attributes.
    let file = std::fs::OpenOptions::new()
        .write(true)
        .open(path)
        .map_err(io_error(path))?;
    let today = day_of(SystemTime::now());
    let modified = file
        .metadata()
        .map_err(io_error(path))?
        .modified()
        .map_err(io_error(path))?;
    if day_of(modified) != today {
        file.set_modified(day_start(today))
            .map_err(io_error(path))?;
    }
    Ok(())
}

/// Deletes the blobs whose day of last use is more than `SERVER_BLOB_UNUSED_MAX_DAYS` before the newest (or today, if that is earlier); how many. Files in `blobs/` not named as blobs are left alone.
pub(crate) fn blobs_expire(paths: &ServerPaths) -> Result<usize, ServerError> {
    let mut blobs = Vec::new();
    for entry in std::fs::read_dir(&paths.blobs).map_err(io_error(&paths.blobs))? {
        let entry = entry.map_err(io_error(&paths.blobs))?;
        let path = entry.path();
        let named = entry.file_name().to_str().is_some_and(blob_id_valid);
        if named && entry.file_type().map_err(io_error(&path))?.is_file() {
            let modified = entry
                .metadata()
                .map_err(io_error(&path))?
                .modified()
                .map_err(io_error(&path))?;
            blobs.push((path, day_of(modified)));
        }
    }
    // A day later than today is a clock's error, never a use, and must not make every other blob look unused.
    let today = day_of(SystemTime::now());
    let Some(newest) = blobs.iter().map(|(_, day)| (*day).min(today)).max() else {
        return Ok(0);
    };
    let mut expired = 0;
    for (path, day) in blobs {
        if newest - day > SERVER_BLOB_UNUSED_MAX_DAYS {
            std::fs::remove_file(&path).map_err(io_error(&path))?;
            expired += 1;
        }
    }
    Ok(expired)
}

/// The date of a UTC day, `YYYY-MM-DD` (the proleptic Gregorian calendar; Howard Hinnant's `civil_from_days`).
pub(crate) fn day_date(day: i64) -> String {
    let z = day + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_are_utc_days_and_start_at_their_midnight() {
        for (time, day) in [
            (0i64, 0),
            (86_399, 0),
            (86_400, 1),
            (-1, -1),
            (-86_400, -1),
            (-86_401, -2),
        ] {
            let at = if time >= 0 {
                UNIX_EPOCH + Duration::from_secs(time as u64)
            } else {
                UNIX_EPOCH - Duration::from_secs(time.unsigned_abs())
            };
            assert_eq!(day_of(at), day, "{time}");
            assert!(day_start(day) <= at && at < day_start(day + 1), "{time}");
        }
    }

    #[test]
    fn a_day_is_dated_by_the_gregorian_calendar() {
        for (day, date) in [
            (0, "1970-01-01"),
            (-1, "1969-12-31"),
            (59, "1970-03-01"),
            (11_016, "2000-02-29"),
            (20_775, "2026-11-18"),
        ] {
            assert_eq!(day_date(day), date, "{day}");
        }
    }
}
