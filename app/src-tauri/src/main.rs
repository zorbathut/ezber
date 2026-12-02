// A Windows release build opens no console window beside the app's; what it would print goes to a log file instead (`log_file`).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // The desktop app. Android loads the library and starts it at `run_android`.
    #[cfg(not(target_os = "android"))]
    shuhari_app::run();
}
