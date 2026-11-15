fn main() {
    // The desktop app. Android loads the library and starts it at `run_android`.
    #[cfg(not(target_os = "android"))]
    ezber_app::run();
}
