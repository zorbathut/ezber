fn main() {
    // The self-drive mode (`src/selfdrive.rs`) reaches into WebKitGTK, so it is built only into Linux development builds.
    println!("cargo::rustc-check-cfg=cfg(selfdrive)");
    let debug = std::env::var_os("CARGO_CFG_DEBUG_ASSERTIONS").is_some();
    if debug && std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        println!("cargo::rustc-cfg=selfdrive");
    }
    tauri_build::build()
}
