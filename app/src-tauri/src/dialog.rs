//! The system's file dialog, for picking a deck package to import. It is opened from Rust through Tauri's dialog plugin, so the page is granted none of the plugin's own commands: what it gets back is a path, through the app's checked command boundary like everything else. Desktop only: Home offers no deck import on Android.

use crate::dto::{DeckPackageChosen, ErrorReport};

/// Asks for a deck package in the system's file dialog, over the main window; blocks until the dialog closes, so it must not run on the main thread.
#[cfg(not(target_os = "android"))]
pub fn deck_package_choose(app: &tauri::AppHandle) -> Result<DeckPackageChosen, ErrorReport> {
    use tauri::Manager;
    use tauri_plugin_dialog::DialogExt;
    let mut dialog = app
        .dialog()
        .file()
        .set_title("Import a deck file")
        .add_filter("Anki deck package", &["apkg"]);
    if let Some(window) = app.get_webview_window("main") {
        dialog = dialog.set_parent(&window);
    }
    let Some(picked) = dialog.blocking_pick_file() else {
        return Ok(DeckPackageChosen::Cancelled);
    };
    let path = picked
        .into_path()
        .map_err(|error| ErrorReport::internal(format!("the file dialog gave no path: {error}")))?;
    let path = path
        .into_os_string()
        .into_string()
        .map_err(|path| shuhari_core::ErrorUser::PathNotUtf8 { path: path.into() })
        .map_err(shuhari_core::Error::from)?;
    Ok(DeckPackageChosen::Chosen { path })
}

/// Android has no deck import yet: an honest front end never asks.
#[cfg(target_os = "android")]
pub fn deck_package_choose(_app: &tauri::AppHandle) -> Result<DeckPackageChosen, ErrorReport> {
    Err(ErrorReport::internal(
        "a deck package was asked for on Android, which has no deck import",
    ))
}
