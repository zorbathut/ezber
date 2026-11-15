//! The heavy computations the app runs by itself, fitting the model and building the efficiency table, run on a thread of their own at the lowest priority, which the threads they start inherit, so that the window and a review sitting stay responsive. Only the computation: the worker that calls `background_compute` takes the session's lock before and after, and a lock taken at low priority would keep the window waiting on a busy machine.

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
                priority_lower(name);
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

/// Gives the calling thread the lowest priority (nice 19), which the threads it starts inherit, on Linux and Android, where nice is per thread; elsewhere nothing, as the platform offers no equally simple way. A failure is logged and the work goes on at normal priority.
fn priority_lower(name: &str) {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        // SAFETY: plain system calls on the calling thread's own id, with no memory passed.
        let result =
            unsafe { libc::setpriority(libc::PRIO_PROCESS, libc::gettid() as libc::id_t, 19) };
        if result != 0 {
            eprintln!(
                "ezber: {name} could not lower its priority, and runs at normal priority: {}",
                std::io::Error::last_os_error()
            );
        }
    }
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    let _ = name;
}
