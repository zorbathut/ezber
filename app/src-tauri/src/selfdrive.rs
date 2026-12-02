//! The self-drive mode of development builds, for checking the app by running it where nobody can click: with `SHUHARI_SELFDRIVE=<script>` the front end runs that script through its own key and button handlers (`app/src/selfdrive.ts`), and `selfdrive_snapshot` saves a PNG of the webview, card frame included, into the absolute directory `SHUHARI_SELFDRIVE_SHOTS` at each step. Reviews it writes are marked as scripted. Not compiled into release builds.
//!
//! A script that fails says why on the console and makes the app exit with status 1 once the window has closed.
//!
//! It runs from a build of its own, with the front end built in, which `cargo test` cannot overwrite with a build lacking it: in `app/`, `CARGO_TARGET_DIR=../../target/selfdrive npx tauri build --debug --no-bundle` (tauri runs cargo in `app/src-tauri`, so the directory is relative to that, and the build lands in the repository's `target/selfdrive`), then `SHUHARI_DATA_DIR=<a scratch copy> SHUHARI_SELFDRIVE=<script> SHUHARI_SELFDRIVE_SHOTS=<absolute dir> WEBKIT_DISABLE_COMPOSITING_MODE=1 xvfb-run -a ../target/selfdrive/debug/shuhari-app`.
//!
//! Under Xvfb, WebKitGTK's compositing mode can leave the webview painting no animation frame until something forces a paint, and a card's shown time waits for one, so a script stalls at its first question; `WEBKIT_DISABLE_COMPOSITING_MODE=1` avoids it.
//!
//! The app builds the efficiency table by itself only for the `efficiency` script, which waits for it; under any other a build would land at a moment that depends on the machine, and change what is offered (`efficiency_builds_on` in `lib.rs`). Likewise it fits the model by itself only for the `autofit` script (`fits_automatic_on`); a fit asked for with the button, as the `fit` script asks, runs under any.
//!
//! Each script's scene is described with the script in `app/src/selfdrive.ts`. A script sets through the settings form what its readings depend on (the urgent cut-off, and for `indicator` the efficiency cut-offs) rather than relying on how a store stands on a given day, and does not depend on whether the efficiency table is in the index: the command-line tool may have built it there.

use std::path::PathBuf;

use tauri::{Manager, State};

use crate::dto::{
    ErrorKind, ErrorReport, SelfdriveCloseRequest, SelfdriveSnapshotRequest,
    SelfdriveWindowSizeRequest,
};

pub const SELFDRIVE_ENV: &str = "SHUHARI_SELFDRIVE";
pub const SELFDRIVE_SHOTS_ENV: &str = "SHUHARI_SELFDRIVE_SHOTS";

#[derive(Clone, Debug)]
pub struct Selfdrive {
    pub script: String,
    pub shots: PathBuf,
}

/// The self-drive mode the environment asks for, if any.
pub fn selfdrive_from_env() -> Result<Option<Selfdrive>, ErrorReport> {
    let Some(script) = std::env::var_os(SELFDRIVE_ENV) else {
        return Ok(None);
    };
    let refused = |message: String| ErrorReport::app(ErrorKind::User, "selfdrive-invalid", message);
    let script = script
        .into_string()
        .map_err(|_| refused(format!("{SELFDRIVE_ENV} is not UTF-8")))?;
    let shots = std::env::var_os(SELFDRIVE_SHOTS_ENV).map(PathBuf::from).filter(|path| path.is_absolute()).ok_or_else(|| refused(format!("{SELFDRIVE_ENV} needs {SELFDRIVE_SHOTS_ENV}, an absolute directory for the snapshots")))?;
    std::fs::create_dir_all(&shots)
        .map_err(|error| refused(format!("{}: {error}", shots.display())))?;
    Ok(Some(Selfdrive { script, shots }))
}

/// The self-drive mode in force, as managed state.
pub struct SelfdriveState(pub Option<Selfdrive>);

/// Whether the script reported a failure when it closed the window, as managed state; the app then exits with status 1 (`selfdrive_exit_status`).
#[derive(Default)]
pub struct SelfdriveOutcome(std::sync::atomic::AtomicBool);

/// The status the app exits with once the window has closed: 1 after a script that failed, 0 otherwise (and outside self-drive mode).
pub fn selfdrive_exit_status(app: &tauri::AppHandle) -> i32 {
    let failed = app
        .try_state::<SelfdriveOutcome>()
        .is_some_and(|outcome| outcome.0.load(std::sync::atomic::Ordering::SeqCst));
    i32::from(failed)
}

/// Sends the webview's console to stdout, so a run's log shows what the page printed (CSP violations included).
pub fn selfdrive_setup(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    if app.state::<SelfdriveState>().0.is_none() {
        return Ok(());
    }
    let window = app
        .get_webview_window("main")
        .ok_or("the main window is missing")?;
    window.with_webview(|webview| {
        use webkit2gtk::{SettingsExt, WebViewExt};
        match WebViewExt::settings(&webview.inner()) {
            Some(settings) => settings.set_enable_write_console_messages_to_stdout(true),
            None => eprintln!(
                "shuhari: selfdrive: the webview has no settings; its console will not reach stdout"
            ),
        }
    })?;
    Ok(())
}

fn snapshot_name_valid(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Saves a PNG of the whole page as the webview draws it now.
#[tauri::command(rename_all = "snake_case")]
pub async fn selfdrive_snapshot(
    window: tauri::WebviewWindow,
    selfdrive: State<'_, SelfdriveState>,
    request: SelfdriveSnapshotRequest,
) -> Result<(), ErrorReport> {
    let Some(selfdrive) = &selfdrive.0 else {
        return Err(ErrorReport::internal(
            "a snapshot was asked for outside self-drive mode",
        ));
    };
    if !snapshot_name_valid(&request.name) {
        return Err(ErrorReport::internal(format!(
            "snapshot name {:?} is not letters, digits, - and _",
            request.name
        )));
    }
    let path = selfdrive.shots.join(format!("{}.png", request.name));
    let (sender, receiver) = std::sync::mpsc::channel::<Result<(), String>>();
    let target = path.clone();
    window
        .with_webview(move |webview| {
            use webkit2gtk::{SnapshotOptions, SnapshotRegion, WebViewExt};
            webview.inner().snapshot(
                SnapshotRegion::FullDocument,
                SnapshotOptions::NONE,
                None::<&webkit2gtk::gio::Cancellable>,
                move |result| {
                    let outcome = result
                        .map_err(|error| error.to_string())
                        .and_then(|surface| {
                            let image = cairo::ImageSurface::try_from(surface)
                                .map_err(|_| "the snapshot is not an image surface".to_string())?;
                            let mut file = std::fs::File::create(&target)
                                .map_err(|error| format!("{}: {error}", target.display()))?;
                            image
                                .write_to_png(&mut file)
                                .map_err(|error| error.to_string())
                        });
                    if sender.send(outcome).is_err() {
                        eprintln!(
                            "shuhari: selfdrive: a snapshot finished after its command gave up"
                        );
                    }
                },
            );
        })
        .map_err(|error| ErrorReport::internal(format!("reaching the webview: {error}")))?;
    let outcome = tauri::async_runtime::spawn_blocking(move || receiver.recv())
        .await
        .map_err(|error| ErrorReport::internal(error.to_string()))?;
    match outcome {
        Ok(Ok(())) => {
            println!("[selfdrive] snapshot {}", path.display());
            Ok(())
        }
        Ok(Err(error)) => Err(ErrorReport::internal(format!(
            "snapshot {}: {error}",
            path.display()
        ))),
        Err(_) => Err(ErrorReport::internal(
            "the webview dropped the snapshot request",
        )),
    }
}

/// Asks the window to close as the user's close button does, so the front end's close handler runs (and takes the card up down) before the window goes; records whether the script failed, for the exit status.
#[tauri::command(rename_all = "snake_case")]
pub async fn selfdrive_close(
    window: tauri::WebviewWindow,
    selfdrive: State<'_, SelfdriveState>,
    outcome: State<'_, SelfdriveOutcome>,
    request: SelfdriveCloseRequest,
) -> Result<(), ErrorReport> {
    outcome
        .0
        .store(request.failed, std::sync::atomic::Ordering::SeqCst);
    if selfdrive.0.is_none() {
        return Err(ErrorReport::internal(
            "closing was asked for outside self-drive mode",
        ));
    }
    window
        .close()
        .map_err(|error| ErrorReport::internal(format!("closing the window: {error}")))
}

/// Sets the window's inner size in logical pixels, so that a script sees the page laid out as on a phone; the page's media queries follow the real width.
#[tauri::command(rename_all = "snake_case")]
pub async fn selfdrive_window_size(
    window: tauri::WebviewWindow,
    selfdrive: State<'_, SelfdriveState>,
    request: SelfdriveWindowSizeRequest,
) -> Result<(), ErrorReport> {
    if selfdrive.0.is_none() {
        return Err(ErrorReport::internal(
            "resizing the window was asked for outside self-drive mode",
        ));
    }
    window
        .set_size(tauri::LogicalSize::new(request.width, request.height))
        .map_err(|error| ErrorReport::internal(format!("resizing the window: {error}")))
}
