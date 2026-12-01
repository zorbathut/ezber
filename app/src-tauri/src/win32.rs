//! The few Windows calls the app makes, through `windows-sys`: the user's known folders, the priority of a computing thread, and, for a release build, which has no console, standard output and error sent to a file and the debugger's output for what cannot go there.

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;

use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::System::Threading::{
    GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_LOWEST,
};
use windows_sys::Win32::UI::Shell::{
    FOLDERID_LocalAppData, FOLDERID_RoamingAppData, KF_FLAG_DEFAULT, SHGetKnownFolderPath,
};

/// The known folders the app uses.
#[derive(Clone, Copy, Debug)]
pub enum KnownFolder {
    /// `%LOCALAPPDATA%`: the user's own, never roamed to another machine.
    LocalAppData,
    /// `%APPDATA%`: the user's, roamed with their profile where a domain roams profiles.
    RoamingAppData,
}

/// Where the current user's `folder` is, as the system says (`SHGetKnownFolderPath`), rather than as an environment variable says, which anything that started the app may have changed.
pub fn known_folder(folder: KnownFolder) -> std::io::Result<PathBuf> {
    let id = match folder {
        KnownFolder::LocalAppData => &FOLDERID_LocalAppData,
        KnownFolder::RoamingAppData => &FOLDERID_RoamingAppData,
    };
    let mut path = std::ptr::null_mut();
    // SAFETY: `id` and `path` are valid for the call; a null token means the calling user.
    let result = unsafe {
        SHGetKnownFolderPath(id, KF_FLAG_DEFAULT as u32, std::ptr::null_mut(), &mut path)
    };
    let found = if result < 0 {
        Err(hresult_error("SHGetKnownFolderPath", result))
    } else if path.is_null() {
        Err(std::io::Error::other(
            "SHGetKnownFolderPath reported success but gave no path",
        ))
    } else {
        // SAFETY: on success `path` is a NUL-terminated wide string the system allocated.
        let wide = unsafe {
            let length = (0..).take_while(|&i| *path.add(i) != 0).count();
            std::slice::from_raw_parts(path, length)
        };
        Ok(PathBuf::from(OsString::from_wide(wide)))
    };
    // SAFETY: the system allocated `path` (or left it null, which this takes) and it is freed once, after its last use.
    unsafe { CoTaskMemFree(path as *const std::ffi::c_void) };
    found
}

/// The error a call that returned a failed HRESULT stands for: its code in hex, and the system's message when it wraps a Win32 error (`HRESULT_FROM_WIN32`, facility 7), as most failures of the file and shell calls do.
fn hresult_error(call: &str, result: i32) -> std::io::Error {
    let code = result as u32;
    let detail = if code & 0xFFFF_0000 == 0x8007_0000 {
        format!(
            ": {}",
            std::io::Error::from_raw_os_error((code & 0xFFFF) as i32)
        )
    } else {
        String::new()
    };
    std::io::Error::other(format!("{call} failed with HRESULT {code:#010x}{detail}"))
}

/// Gives the calling thread the priority below normal but one (`THREAD_PRIORITY_LOWEST`). Unlike nice on Linux, the threads it starts afterwards do not inherit it.
pub fn thread_priority_lowest() -> std::io::Result<()> {
    // SAFETY: `GetCurrentThread` gives a pseudo-handle to the calling thread, which needs no closing.
    if unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_LOWEST) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

/// Makes `file` the process's standard output and error for good. Rust's standard library looks the handle up at every write (`print!`, `eprint!`, a panic's message), so whatever Rust code writes there goes to `file` from here on; the handle is never closed.
pub fn std_handles_set(file: std::fs::File) -> std::io::Result<()> {
    use std::os::windows::io::IntoRawHandle;
    use windows_sys::Win32::System::Console::{STD_ERROR_HANDLE, STD_OUTPUT_HANDLE, SetStdHandle};
    let handle = file.into_raw_handle();
    for id in [STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
        // SAFETY: `handle` is an open file handle this process owns and never closes.
        if unsafe { SetStdHandle(id, handle) } == 0 {
            return Err(std::io::Error::last_os_error());
        }
    }
    Ok(())
}

/// Writes `text` to the debugger's output (seen in a debugger, or with Sysinternals' DebugView), the one place left to report that the log file could not be set up.
pub fn debug_output(text: &str) {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::Diagnostics::Debug::OutputDebugStringW;
    let wide: Vec<u16> = std::ffi::OsStr::new(text)
        .encode_wide()
        .chain([0])
        .collect();
    // SAFETY: `wide` is NUL-terminated and outlives the call.
    unsafe { OutputDebugStringW(wide.as_ptr()) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_known_folders_are_absolute_and_exist() {
        for folder in [KnownFolder::LocalAppData, KnownFolder::RoamingAppData] {
            let path = known_folder(folder).unwrap();
            assert!(path.is_absolute(), "{folder:?}: {}", path.display());
            assert!(path.is_dir(), "{folder:?}: {}", path.display());
        }
    }

    #[test]
    fn a_failed_hresult_names_its_code_and_a_wrapped_win32_error_s_message() {
        // HRESULT_FROM_WIN32(ERROR_FILE_NOT_FOUND), and E_FAIL, which wraps nothing.
        let wrapped = hresult_error("Call", 0x8007_0002_u32 as i32).to_string();
        let message = std::io::Error::from_raw_os_error(2).to_string();
        assert!(
            wrapped.contains("0x80070002") && wrapped.contains(&message),
            "{wrapped}"
        );
        let other = hresult_error("Call", 0x8000_4005_u32 as i32).to_string();
        assert!(other.contains("0x80004005"), "{other}");
    }

    #[test]
    fn a_thread_can_lower_its_priority() {
        std::thread::spawn(thread_priority_lowest)
            .join()
            .unwrap()
            .unwrap();
    }
}
