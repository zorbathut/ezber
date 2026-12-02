//! The heavy computations the app runs by itself, fitting the model and building the efficiency table, run on a thread of their own at the lowest priority, so that the window and a review sitting stay responsive. Only the computation: the worker that calls `background_compute` takes the session's lock before and after, and a lock taken at low priority would keep the window waiting on a busy machine.
//!
//! **Which threads.** The computation passes `priority_lower` to the core as its per-thread hook (`worker_start`), which every thread the core spawns calls first. On Linux and Android that changes nothing more: nice is per thread and inherited, so lowering the computing thread already lowered everything it starts. On Windows threads inherit no priority, and the hook is what lowers the core's threads. It cannot reach the helper thread fsrs-rs starts beside each fit (`training_windowed.rs`), which shares every batch's gradient with the fit's thread (both claim 8-card groups): an accepted limitation, under which about half of a fit's computing runs at normal priority on Windows.

use crate::dto::ErrorReport;

/// Runs `work` on a thread named `name` at the lowest priority, and returns what it returns; a panic in it is raised again on the calling thread.
pub fn background_compute<T: Send>(
    name: &str,
    work: impl FnOnce() -> Result<T, ErrorReport> + Send,
) -> Result<T, ErrorReport> {
    std::thread::scope(|scope| {
        let computing = std::thread::Builder::new()
            .name(name.to_string())
            .spawn_scoped(scope, || {
                priority_lower();
                work()
            })
            .map_err(|error| {
                ErrorReport::internal(format!("the {name} thread could not be started: {error}"))
            })?;
        match computing.join() {
            Ok(outcome) => outcome,
            Err(panic) => std::panic::resume_unwind(panic),
        }
    })
}

/// Gives the calling thread the lowest priority: nice 19 on Linux and Android, where nice is per thread; elsewhere nothing, as the platform offers no equally simple way, but on Windows `THREAD_PRIORITY_LOWEST`. That is below every thread at normal priority, the window's among them, as nice 19 is. Not `THREAD_PRIORITY_IDLE`, below even other programs' background work, which a busy machine could keep from ever finishing; nor `THREAD_MODE_BACKGROUND_BEGIN`, which lowers the thread's disk and memory priority too, so that the fit's training set would be the first memory paged out. A failure is logged and the work goes on at normal priority.
pub fn priority_lower() {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    // SAFETY: plain system calls on the calling thread's own id, with no memory passed.
    let result =
        match unsafe { libc::setpriority(libc::PRIO_PROCESS, libc::gettid() as libc::id_t, 19) } {
            0 => Ok(()),
            _ => Err(std::io::Error::last_os_error()),
        };
    #[cfg(windows)]
    let result = crate::win32::thread_priority_lowest();
    #[cfg(not(any(target_os = "linux", target_os = "android", windows)))]
    let result: std::io::Result<()> = Ok(());
    if let Err(error) = result {
        let thread = std::thread::current();
        eprintln!(
            "shuhari: the {} thread could not lower its priority, and runs at normal priority: {error}",
            thread.name().unwrap_or("unnamed")
        );
    }
}
