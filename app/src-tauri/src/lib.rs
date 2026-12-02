//! The Shuhari app: a Tauri shell over the core, on the desktop (`run`) and on Android (`run_android`). See `ipc` for the commands, `commands` for what they do, and `app/src` for the front end.

pub mod app_state;
mod background;
pub mod commands;
pub mod data_dir;
mod dialog;
pub mod dto;
pub mod efficiency_build;
pub mod generate;
pub mod ipc;
#[cfg(any(windows, test))]
mod log_file;
#[cfg(any(target_os = "android", test))]
mod logcat;
pub mod media_scheme;
pub mod model_fit_run;
#[cfg(selfdrive)]
pub mod selfdrive;
pub mod sync_run;
#[cfg(windows)]
mod win32;

use std::path::Path;

#[cfg(not(target_os = "android"))]
use shuhari_core::env::env_retired_check;
use shuhari_core::env::{Clock, Moment, Random};
use tauri::{Manager, RunEvent};

use crate::app_state::{AppStartup, AppState, BACKUP_EVERY_WRITES};
#[cfg(not(target_os = "android"))]
use crate::data_dir::{DataDirEnv, data_dir_current};
use crate::dto::ErrorReport;
#[cfg(any(not(target_os = "android"), test))]
use crate::dto::SyncOff;
use crate::efficiency_build::efficiency_runner_default;
use crate::media_scheme::{MEDIA_SCHEME, media_respond};
use crate::model_fit_run::model_fit_runner_default;
use crate::sync_run::{SyncAllowance, sync_remote_open_http};
#[cfg(not(target_os = "android"))]
use shuhari_core::store::StorePaths;
#[cfg(not(target_os = "android"))]
use shuhari_sync::config::sync_config_path;

struct ClockSystem;

impl Clock for ClockSystem {
    fn now(&mut self) -> Moment {
        let now = chrono::Local::now();
        Moment {
            time_ms: now.timestamp_millis(),
            utc_offset_minutes: now.offset().local_minus_utc() / 60,
        }
    }
}

struct RandomSystem;

impl Random for RandomSystem {
    fn bytes_16(&mut self) -> [u8; 16] {
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes).expect("the operating system's random source failed");
        bytes
    }
}

/// Where Anki keeps its collection in its first profile, which the import field suggests until something has been imported: on Windows under the roaming AppData, where Anki's installer keeps it; elsewhere in the Flatpak install's data. None while self-driving: a script imports only a collection it names, never the real one by default.
#[cfg(not(target_os = "android"))]
fn collection_path_default(env: &DataDirEnv, selfdriving: bool) -> Option<String> {
    if selfdriving {
        return None;
    }
    #[cfg(windows)]
    let collection = env
        .roaming_app_data
        .as_ref()
        .filter(|roaming| roaming.is_absolute())?
        .join(r"Anki2\User 1\collection.anki2");
    #[cfg(not(windows))]
    let collection = Path::new(
        env.home
            .as_ref()
            .filter(|home| Path::new(home).is_absolute())?,
    )
    .join(".var/app/net.ankiweb.Anki/data/Anki2/User 1/collection.anki2");
    Some(collection.to_string_lossy().into_owned())
}

/// Whether the app builds the efficiency table by itself: always, but while self-driving a script other than `efficiency` (`app/src/selfdrive.ts` names the scripts), so that what such a script is offered never depends on when a build lands.
fn efficiency_builds_on(selfdrive: Option<&str>) -> bool {
    selfdrive.is_none_or(|script| script.split(':').next() == Some("efficiency"))
}

/// Whether the app fits the model by itself when a fit is due: always, but while self-driving a script other than `autofit`, so that no fit lands at a moment that depends on the machine. A fit asked for with the button runs under any script.
fn fits_automatic_on(selfdrive: Option<&str>) -> bool {
    selfdrive.is_none_or(|script| script.split(':').next() == Some("autofit"))
}

/// The variable that lets a development build sync for one run.
pub const SYNC_ALLOW_ENV: &str = "SHUHARI_SYNC_ALLOW";

/// Why a desktop app does not sync, if it does not. A copy of a store set up to sync carries its settings and its device id, and would sync as the original, sending whatever the copy holds into the real log; a development build's data directory is often such a copy, so it syncs only when `allow` (`SHUHARI_SYNC_ALLOW`) is `1`. Self-driving, only the `sync` script syncs, and only on a store not set up to sync when the app opened (`set_up_at_open`), as it sets sync up itself. A release build always syncs.
#[cfg(any(not(target_os = "android"), test))]
fn sync_withheld(
    debug: bool,
    allow: Option<&std::ffi::OsStr>,
    selfdrive: Option<&str>,
    set_up_at_open: bool,
) -> Option<SyncOff> {
    if debug && allow != Some(std::ffi::OsStr::new("1")) {
        return Some(SyncOff::DevelopmentBuild);
    }
    match selfdrive {
        None => None,
        Some(script) if script.split(':').next() != Some("sync") => Some(SyncOff::SelfdriveScript),
        Some(_) if set_up_at_open => Some(SyncOff::SelfdriveStoreSetUp),
        Some(_) => None,
    }
}

#[cfg(not(target_os = "android"))]
fn app_open(selfdrive: Option<&str>) -> Result<AppState, ErrorReport> {
    let env = DataDirEnv::current();
    let dir = data_dir_current(&env)?;
    // Read before the store opens, and so before any round can start.
    let set_up_at_open = sync_config_path(&StorePaths::new(&dir)).exists();
    let sync = match sync_withheld(
        cfg!(debug_assertions),
        std::env::var_os(SYNC_ALLOW_ENV).as_deref(),
        selfdrive,
        set_up_at_open,
    ) {
        None => SyncAllowance::Allowed(sync_remote_open_http()),
        Some(off) => {
            eprintln!("shuhari: this app does not sync: {off:?}");
            SyncAllowance::Withheld(off)
        }
    };
    app_open_in(
        &dir,
        collection_path_default(&env, selfdrive.is_some()),
        selfdrive,
        sync,
    )
}

/// The app's state over the store in `dir`, with `collection_path` suggested in the import field.
fn app_open_in(
    dir: &Path,
    collection_path: Option<String>,
    selfdrive: Option<&str>,
    sync: SyncAllowance,
) -> Result<AppState, ErrorReport> {
    let mut state = AppState::open(
        dir,
        Box::new(ClockSystem),
        Box::new(RandomSystem),
        selfdrive.is_some(),
        BACKUP_EVERY_WRITES,
        collection_path,
        efficiency_builds_on(selfdrive).then(efficiency_runner_default),
        model_fit_runner_default(),
        fits_automatic_on(selfdrive),
        sync,
    )?;
    state.info_mut().selfdrive = selfdrive.map(str::to_string);
    Ok(state)
}

/// Serves one media request, on a thread of its own so the webview never waits on the disk.
fn media_handler(
    context: tauri::UriSchemeContext<'_, tauri::Wry>,
    request: tauri::http::Request<Vec<u8>>,
    responder: tauri::UriSchemeResponder,
) {
    let app = context.app_handle().clone();
    std::thread::spawn(move || {
        let response = match app.state::<AppStartup>().get() {
            Ok(state) => {
                let response = media_respond(&state.media_resolver(), state.media_base(), &request);
                if cfg!(debug_assertions) && state.info().selfdrive.is_some() {
                    println!(
                        "[shuharimedia] {} {} -> {}",
                        request.method(),
                        request.uri(),
                        response.status().as_u16()
                    );
                }
                response
            }
            Err(_) => {
                let mut response = tauri::http::Response::new(Vec::new());
                *response.status_mut() = tauri::http::StatusCode::SERVICE_UNAVAILABLE;
                response
            }
        };
        responder.respond(response);
    });
}

/// On SIGTERM, SIGHUP or SIGINT (a logout, a terminal closing, Ctrl-C), does what closing the window does on the Rust side, the card up taken down (without the focus lapses only the page knows) and the log backed up, then exits; the exit runs `commands::close` again, which then has nothing left to do. A panic on the main thread ends the process without either: what was recorded before it is safe, a card up at that moment is not recorded at all.
#[cfg(all(unix, not(target_os = "android")))]
fn signals_watch(app: tauri::AppHandle) {
    use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
    let mut signals = match signal_hook::iterator::Signals::new([SIGTERM, SIGHUP, SIGINT]) {
        Ok(signals) => signals,
        Err(error) => {
            eprintln!(
                "shuhari: cannot watch for termination signals; a card up when the app is killed will not be taken down: {error}"
            );
            return;
        }
    };
    std::thread::spawn(move || {
        if let Some(signal) = signals.forever().next() {
            eprintln!("shuhari: signal {signal}: closing");
            if let Ok(state) = app.state::<AppStartup>().get() {
                for line in commands::close(state) {
                    eprintln!("shuhari: {line}");
                }
            }
            app.exit(0);
        }
    });
}

/// Reports why the app could not start, or starts a round of sync if it is set up, and the fit its store may be due.
fn startup_kick(startup: &AppStartup) {
    match startup.get() {
        Err(error) => eprintln!("shuhari: cannot start: {}", error.message),
        Ok(state) => {
            state.sync().round_start();
            // Off the window's thread: reading whether a fit is due reads the whole log.
            let state = std::sync::Arc::clone(state);
            std::thread::spawn(move || state.model_fit_kick_automatic());
        }
    }
}

#[cfg(not(target_os = "android"))]
pub fn run() {
    // A development build has a console.
    #[cfg(windows)]
    if !cfg!(debug_assertions) {
        log_file::log_file_redirect();
    }
    // Before any variable is read: one under its name from before the rename, ignored, would open the real store.
    let env_checked =
        env_retired_check(std::env::vars_os().map(|(name, _)| name)).map_err(ErrorReport::from);
    #[cfg(selfdrive)]
    let selfdrive = env_checked.and_then(|()| selfdrive::selfdrive_from_env());
    #[cfg(selfdrive)]
    let startup = AppStartup::new(selfdrive.clone().and_then(|selfdrive| {
        app_open(
            selfdrive
                .as_ref()
                .map(|selfdrive| selfdrive.script.as_str()),
        )
    }));
    #[cfg(not(selfdrive))]
    let startup = AppStartup::new(env_checked.and_then(|()| app_open(None)));
    startup_kick(&startup);
    let builder = tauri::Builder::default()
        .manage(startup)
        .register_asynchronous_uri_scheme_protocol(MEDIA_SCHEME, media_handler)
        // Its dialogs are opened from Rust (`dialog`); no capability grants the page its commands.
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(ipc::command_handler());
    #[cfg(selfdrive)]
    let builder = builder
        .manage(selfdrive::SelfdriveState(selfdrive.ok().flatten()))
        .manage(selfdrive::SelfdriveOutcome::default())
        .setup(selfdrive::selfdrive_setup);
    let app = builder
        .build(tauri::generate_context!())
        .expect("the window system or the webview failed to start");
    // Windows has no such signals; a card up at logoff or shutdown stays unrecorded, as after a crash.
    #[cfg(unix)]
    signals_watch(app.handle().clone());
    app.run(|app, event| {
        if let RunEvent::Exit = event {
            if let Ok(state) = app.state::<AppStartup>().get() {
                for line in commands::close(state) {
                    eprintln!("shuhari: {line}");
                }
            }
            #[cfg(selfdrive)]
            {
                let status = selfdrive::selfdrive_exit_status(app);
                if status != 0 {
                    eprintln!("shuhari: selfdrive: the script failed");
                    std::process::exit(status);
                }
            }
        }
    });
}

/// The Android app: the store lives in the app's private data directory, which Tauri knows only once the app is built, so it is opened in `setup`. A debug build is an app of its own there (the `.debug` application id), with a store of its own, which stands in for the desktop's `SHUHARI_DATA_DIR` guard. There is no import suggestion, no signal watch and no self-drive.
///
/// Android starts this once per process, however often the activity is recreated.
#[cfg(target_os = "android")]
#[tauri::mobile_entry_point]
pub fn run_android() {
    let logcat = logcat::logcat_stdio_redirect();
    // The offset the clock gives every event; without it the phone's local times cannot be checked.
    eprintln!(
        "shuhari: starting, version {}, build {}, the clock's UTC offset {} minutes",
        env!("CARGO_PKG_VERSION"),
        option_env!("SHUHARI_BUILD_ID").unwrap_or("unnamed"),
        ClockSystem.now().utc_offset_minutes
    );
    let app = tauri::Builder::default()
        .register_asynchronous_uri_scheme_protocol(MEDIA_SCHEME, media_handler)
        .invoke_handler(ipc::command_handler())
        .setup(|app| {
            let dir = app
                .path()
                .app_data_dir()
                .map_err(|error| {
                    ErrorReport::internal(format!("the app's data directory is unknown: {error}"))
                })
                // The app data directory is the app's whole private directory (`/data/user/0/<id>`, the WebView's own files among others), so the store takes a directory of its own in it.
                .map(|dir| dir.join("shuhari"));
            if let Ok(dir) = &dir {
                eprintln!("shuhari: the store is in {}", dir.display());
            }
            let startup = AppStartup::new(dir.and_then(|dir| {
                app_open_in(
                    &dir,
                    None,
                    None,
                    // The phone's store is its own, in the app's private directory, never a copy: the debug build syncs.
                    SyncAllowance::Allowed(sync_remote_open_http()),
                )
            }));
            startup_kick(&startup);
            app.manage(startup);
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("the webview failed to start");
    // Tauri ends the event loop when the activity is destroyed (Back on Home, or the system reclaiming it while away), which takes a card left up down as closing the desktop's window does. A process the system kills outright records nothing more.
    let code = app.run_return(|app, event| {
        if let RunEvent::Exit = event
            && let Ok(state) = app.state::<AppStartup>().get()
        {
            for line in commands::close(state) {
                eprintln!("shuhari: {line}");
            }
        }
    });
    if let Some(logcat) = logcat {
        logcat.finish(std::time::Duration::from_secs(1));
    }
    // Not `std::process::exit` (what `App::run` does): it runs the C++ static destructors of Android's own libraries while their threads still run, and the renderer's threads then abort on a destroyed mutex. Everything of ours is written and closed by now.
    // SAFETY: ends the process at once; nothing here is left half done.
    unsafe { libc::_exit(code) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(target_os = "android"))]
    #[test]
    fn a_self_driving_app_suggests_no_collection_to_import() {
        let env = DataDirEnv {
            home: Some("/home/someone".into()),
            roaming_app_data: Some(r"C:\Users\someone\AppData\Roaming".into()),
            ..DataDirEnv::default()
        };
        assert!(collection_path_default(&env, false).is_some());
        assert_eq!(collection_path_default(&env, true), None);
    }

    #[test]
    fn a_self_driving_app_builds_the_efficiency_table_only_for_the_efficiency_script() {
        assert!(efficiency_builds_on(None));
        assert!(efficiency_builds_on(Some("efficiency")));
        assert!(!efficiency_builds_on(Some("indicator")));
        assert!(!efficiency_builds_on(Some("stage4:threshold=0.9")));
    }

    #[test]
    fn a_development_build_syncs_only_when_allowed_and_a_self_drive_only_for_the_sync_script_on_a_store_not_set_up()
     {
        let allow = Some(std::ffi::OsStr::new("1"));
        assert_eq!(
            sync_withheld(false, None, None, true),
            None,
            "a release build syncs"
        );
        assert_eq!(
            sync_withheld(true, None, None, true),
            Some(SyncOff::DevelopmentBuild)
        );
        assert_eq!(
            sync_withheld(true, Some(std::ffi::OsStr::new("yes")), None, true),
            Some(SyncOff::DevelopmentBuild)
        );
        assert_eq!(sync_withheld(true, allow, None, true), None);
        assert_eq!(
            sync_withheld(true, None, Some("sync:port=8470"), false),
            Some(SyncOff::DevelopmentBuild)
        );
        assert_eq!(
            sync_withheld(true, allow, Some("sync:port=8470"), false),
            None
        );
        assert_eq!(
            sync_withheld(true, allow, Some("sync:port=8470"), true),
            Some(SyncOff::SelfdriveStoreSetUp)
        );
        assert_eq!(
            sync_withheld(true, allow, Some("stage4"), false),
            Some(SyncOff::SelfdriveScript)
        );
    }

    #[test]
    fn a_self_driving_app_fits_by_itself_only_for_the_autofit_script() {
        assert!(fits_automatic_on(None));
        assert!(fits_automatic_on(Some("autofit")));
        assert!(!fits_automatic_on(Some("fit")));
        assert!(!fits_automatic_on(Some("efficiency")));
    }
}
