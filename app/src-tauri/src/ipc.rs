//! The Tauri commands: thin wrappers that take the app state from the runtime and run `commands` on a worker thread, never on the window's main thread, so the window does not freeze while a command waits for the session. `commands!` lists every command once, with its request and response types: the handler Tauri dispatches to and the command table `generate` emits for the front end are both built from that list, and a compile-time check holds each wrapper to the types listed.
//!
//! Every command takes its input as one argument named `request` (`()` for a command that takes none, which the front end sends as `null`).
//!
//! **Order.** Worker threads can run commands at the same moment, but every command that touches the session holds its lock throughout, so two review steps never interleave: each sees the session as the previous one left it, and one sent out of turn is refused as a transition (`commands` tests this). The front end sends one review step at a time and waits for its answer, so steps are applied in the order the user made them.

use tauri::State;

use crate::app_state::{AppStartup, AppState};
use crate::commands;
use crate::dto::{
    AppInfo, BrowseCard, BrowseCardRequest, BrowseFound, BrowseSearchRequest, DeckHandoverRequest,
    DeckImportPreview, DeckImportPreviewRequest, DeckImportRun, DeckImportRunRequest,
    DeckPackageChosen, ErrorReport, EventWritten, ImportRunOutcome, ImportRunRequest, ModelFitRun,
    ReviewAbandonRequest, ReviewAbandoned, ReviewAnswer, ReviewContinueRequest,
    ReviewCorrectRequest, ReviewGradeRequest, ReviewNext, ReviewPrevious, ReviewRevealRequest,
    ReviewShownRequest, SelfdriveCloseRequest, SelfdriveSnapshotRequest,
    SelfdriveWindowSizeRequest, SettingsSetRequest, Status, SyncPasswordChangeRequest,
    SyncSetupRequest, SyncState,
};
use crate::generate::CommandSpec;

/// Runs `work` on a worker thread with the app state; a panic in it comes back as an internal error.
async fn worker<T: Send + 'static>(
    startup: State<'_, AppStartup>,
    work: impl FnOnce(&AppState) -> Result<T, ErrorReport> + Send + 'static,
) -> Result<T, ErrorReport> {
    let state = startup.get()?.clone();
    tauri::async_runtime::spawn_blocking(move || commands::guarded(&state, work))
        .await
        .map_err(|error| ErrorReport::internal(format!("the worker thread failed: {error}")))?
}

/// Runs `work` on a blocking thread with the app's handle, for a command that needs the window system rather than the app state; a panic in it comes back as an internal error.
async fn worker_app<T: Send + 'static>(
    app: tauri::AppHandle,
    work: impl FnOnce(&tauri::AppHandle) -> Result<T, ErrorReport> + Send + 'static,
) -> Result<T, ErrorReport> {
    tauri::async_runtime::spawn_blocking(move || {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(&app))).unwrap_or_else(
            |panic| {
                Err(ErrorReport::internal(format!(
                    "a bug stopped the command: {}",
                    commands::panic_text(&*panic)
                )))
            },
        )
    })
    .await
    .map_err(|error| ErrorReport::internal(format!("the worker thread failed: {error}")))?
}

/// Lists every command once: `plain` ones take no input (`request: ()`) and call `commands::<name>(state)`, `request` ones call `commands::<name>(state, request)`; `window` ones take no input and call `dialog::<name>(app)` with the app's handle; `debug` ones are written in `selfdrive` and exist only in development builds.
macro_rules! commands {
    (
        plain { $($plain:ident => $plain_response:ty;)* }
        request { $($name:ident: $request:ty => $response:ty;)* }
        window { $($window:ident => $window_response:ty;)* }
        debug { $($debug:ident: $debug_request:ty => $debug_response:ty;)* }
    ) => {
        /// Every command, in the order the generated command table lists them.
        pub fn command_specs() -> Vec<CommandSpec> {
            vec![
                $(CommandSpec::request::<(), $plain_response>(stringify!($plain)),)*
                $(CommandSpec::request::<$request, $response>(stringify!($name)),)*
                $(CommandSpec::request::<(), $window_response>(stringify!($window)),)*
                $(CommandSpec::request::<$debug_request, $debug_response>(stringify!($debug)),)*
            ]
        }

        $(
            #[tauri::command(rename_all = "snake_case")]
            async fn $plain(startup: State<'_, AppStartup>, request: ()) -> Result<$plain_response, ErrorReport> {
                let () = request;
                worker(startup, commands::$plain).await
            }
        )*

        $(
            #[tauri::command(rename_all = "snake_case")]
            async fn $name(startup: State<'_, AppStartup>, request: $request) -> Result<$response, ErrorReport> {
                worker(startup, move |state| commands::$name(state, request)).await
            }
        )*

        $(
            #[tauri::command(rename_all = "snake_case")]
            async fn $window(app: tauri::AppHandle, request: ()) -> Result<$window_response, ErrorReport> {
                let () = request;
                worker_app(app, crate::dialog::$window).await
            }
        )*

        /// The handler Tauri dispatches commands to.
        pub fn command_handler() -> impl Fn(tauri::ipc::Invoke) -> bool + Send + Sync + 'static {
            #[cfg(selfdrive)]
            {
                tauri::generate_handler![$($plain,)* $($name,)* $($window,)* $(crate::selfdrive::$debug,)*]
            }
            #[cfg(not(selfdrive))]
            {
                tauri::generate_handler![$($plain,)* $($name,)* $($window,)*]
            }
        }
    };
}

commands! {
    plain {
        app_info => AppInfo;
        status => Status;
        review_next => ReviewNext;
        review_new => ReviewNext;
        review_previous => ReviewPrevious;
        model_fit_start => ModelFitRun;
        sync_state => SyncState;
        sync_forget => SyncState;
        sync_now => SyncState;
        sync_push => SyncState;
    }
    request {
        import_run: ImportRunRequest => ImportRunOutcome;
        deck_import_preview: DeckImportPreviewRequest => DeckImportPreview;
        deck_import_run: DeckImportRunRequest => DeckImportRun;
        deck_handover: DeckHandoverRequest => EventWritten;
        settings_set: SettingsSetRequest => EventWritten;
        review_shown: ReviewShownRequest => ();
        review_reveal: ReviewRevealRequest => ReviewAnswer;
        review_grade: ReviewGradeRequest => EventWritten;
        review_continue: ReviewContinueRequest => EventWritten;
        review_abandon: ReviewAbandonRequest => ReviewAbandoned;
        review_correct: ReviewCorrectRequest => EventWritten;
        sync_setup: SyncSetupRequest => SyncState;
        sync_password_change: SyncPasswordChangeRequest => SyncState;
        browse_search: BrowseSearchRequest => BrowseFound;
        browse_card: BrowseCardRequest => BrowseCard;
    }
    window {
        deck_package_choose => DeckPackageChosen;
    }
    debug {
        selfdrive_snapshot: SelfdriveSnapshotRequest => ();
        selfdrive_close: SelfdriveCloseRequest => ();
        selfdrive_window_size: SelfdriveWindowSizeRequest => ();
    }
}
