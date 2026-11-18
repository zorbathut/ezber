# Ezber

Ezber is a spaced-repetition system for mass memorization — the goal is "a better Anki". It is one fragment of a larger self-directed-learning megaproject (combining ideas from Anki, Khan Academy, Beast Academy, and Duolingo); for now the megaproject is mostly out of scope, but decisions that would needlessly foreclose it are worth flagging.

## Standards

The following files are part of these instructions; read and follow them:

- `CLAUDE-general.md` — language-agnostic standards (interaction, commits, workflow, coding, testing).
- `CLAUDE-rust.md` — the expected language for the spaced-repetition core.
- `CLAUDE-typescript.md` — the expected language for web/desktop UI.
- `CLAUDE-python.md` — research tooling, data analysis, and algorithm experiments (the FSRS research ecosystem is largely Python).

## Target shape (tentative)

- Combined desktop + web app, highly cross-platform, in the spirit of Anki.
- The scheduling / memory-model core is likely to be a library linkable from multiple languages (desktop shell, web via WASM, possibly mobile). Rust is the leading candidate; this is not yet decided.
- Persisted user data (collections, review history) falls under the "Persisted formats" rule in `CLAUDE-general.md`: old data must always load. Review logs in particular are irreplaceable research data — never discard or lossily transform them.

## Layout

- `DESIGN.md` — what the ideal program would do and why, with evidence labels and open decisions.
- `core/` — the Rust library (`ezber-core`): store and event log, Anki import, card rendering, memory model, scheduler, review session. No UI, no wall clock, no fixed paths.
- `cli/` — `ezber-cli`, a command-line front end to the core; always takes `--data-dir`.
- `app/` — the desktop app: `src-tauri/` (Tauri shell over the core) and `src/` (Svelte and TypeScript front end). A development build refuses to start without `EZBER_DATA_DIR`, so it cannot touch real data.
- Running the app or its self-drive after tests: `cargo test` leaves `target/debug/ezber-app` without its front end, so build them with their own target dir as `app/src-tauri/src/selfdrive.rs` documents (`CARGO_TARGET_DIR=../../target/selfdrive npx tauri build --debug --no-bundle` in `app/`: tauri runs cargo from `app/src-tauri`) and run `target/selfdrive/debug/ezber-app` from the repository root.
- `scripts/` — shell scripts for the Android build (see "Android" below), and `selfdrive-sync.sh`, which runs the app's self-drive `sync` script against a throwaway server.
- `sync/` — `ezber-sync`: one round of sync with a server (`round.rs`), written once against a small remote interface (`remote.rs`), which `encrypted.rs` provides by sealing everything on the device (`crypt.rs`) over a transport of ciphertext (`transport.rs`; the HTTP client is `http.rs`); the protocol's types (`protocol.rs`), joining an account and changing its password (`account.rs`), and a device's settings (`config.rs`).
- `server/` — `ezber-server`, the sync server: per user a mailbox numbering sealed records as they arrive and the user's sealed links to their files; one store of sealed blobs for all users. It never sees a password or plaintext. `server/README.md` has how to deploy it and what its operator can still see and do.
- `research/` — the Python backtest package, its Rust FSRS driver, and the frozen model parameters used by the forward check.
- `corpus/` — our own indexes of the reference material: `README.md`, `projects.md` (survey of open-source Anki alternatives and related projects), `data/README.md` (datasets and how to get them), and `papers/<topic>/README.md` (paper summaries, DOIs and which have local copies). These are our writing and are versioned here. The files they describe are not; see below.
- `inbox/` — drop directory for files to be filed into the reference tree. Ignored by git.

### Sync

DESIGN.md section 18 is the design, written before sync was encrypted on the device (its "the server ... may read the data" no longer holds; `server/README.md` says what the server can see). The core merges events by id and folds them by time; the files an import names (`core/src/store_file.rs`) travel by kind and name, each checked against its name before it is written, and an import is merged only once its files are here. Everything is encrypted on the device: the password is stretched with argon2id into `auth` (the secret a device signs in with) and a key that wraps the account's key, which every record, link and file is sealed under; the server keeps ciphertext and hashes only. Users are added on the server with `ezber-server user add NAME`, which prints a setup code. The first device sets the account up with `ezber-cli sync-setup --data-dir D --server URL --user NAME --password-file F --setup-code-file C`; every other joins without `--setup-code-file`; `ezber-cli sync-password` changes the password. Setup writes `sync.json` beside the store (mode 600: `auth` and the account key, never the password) and creates the store for a device joining with nothing; `ezber-cli sync --data-dir D` syncs. A record a device cannot read is skipped and counted, and offered again only under a new mailbox id. The server speaks plain HTTP for an HTTPS proxy in front; a device takes `http://` but warns at every sync unless the server is on its own machine. The server draws each mailbox id anew at every start, so a restore is stop, restore, start. Tests run the server on loopback ports only. The app sets sync up on Home with the same checks (joining the account on a thread of its own, the setup code optional, for the first device), changes the password there, stops every run while the server refuses its credentials or key until the password is entered again, and syncs by itself (`app/src-tauri/src/sync_run.rs`: at start, when Home is shown, after answers and as it goes to the background); while sync is set up, an automatic refit waits for a round since start.

**A copy of a store set up to sync carries its credentials and the account's key (`sync.json`) and its device id**, and syncs as the original: whatever the copy holds, scripted reviews included, would go into the real log on the real server. So a development build of the app (every self-drive build among them) syncs only when `EZBER_SYNC_ALLOW=1` is set for that run, and Home says so when it does not; the self-drive `sync` script also refuses a store already set up to sync. A release build always syncs. `ezber-cli sync` on a copy would likewise sync as the original; it runs only when asked, so never run it on a scratch copy of a synced store (remove the copy's `sync.json` first).

Reference material is kept outside this repository, in the sibling directory `../ezber-reference/`. It is not checked in anywhere: it is large, third-party, or private. A checkout on another machine will not have it.

A path beginning `corpus/` names the same relative path in both trees. The index files above live in this repository, and `../ezber-reference/corpus/` holds symlinks to them so they sit beside the files they describe. Everything else under `corpus/`, and everything under `personal/`, exists only in the reference tree.

- `../ezber-reference/corpus/src/` — cloned source of Anki and other SRS projects. Read-only reference: don't build or execute code from here without a specific reason.
- `../ezber-reference/corpus/papers/` — research papers, organized by topic subdirectory.
- `../ezber-reference/corpus/data/` — datasets (or, for large ones, a record of where to get them).
- `../ezber-reference/personal/` — the owner's own Anki collection snapshot and browser visit timestamps. Private. See its `README.md`.
- `../ezber-reference/.venv-hf/` and `.hf-home/` — the Hugging Face CLI used to fetch gated datasets, and its auth token. Never copy the token into this repository.

## Android

A debuggable build of the app for a phone, which joins the desktop through the sync server (see "Sync" above): a fresh install has an empty store with a device id of its own, and Home's Sync block takes the server's URL, the user name and the password (and the setup code, on the account's first device); its first round takes in every event, then the snapshots and media lists each import needs, then the media the cards reference. The app is usable once the events are in; cards show without pictures that have not arrived yet.

- **Tools.** `source scripts/android-env.sh` sets the SDK, NDK, JDK, Gradle and emulator homes under `~/Android` (or `$EZBER_ANDROID_ROOT`) for that shell only; it sets nothing a desktop build reads.
- **Build.** `scripts/android-build.sh` builds the APK for a phone (`scripts/android-build.sh x86_64` for the emulator) and prints its path, `app/src-tauri/gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk`. It is a debug build, debuggable and signed with the debug key, with our crates optimised, in `target/android`; each event it writes names the commit it was built from (`client.build`). Only this build is supported: `tauri android dev` would run under the desktop's development CSP and dev server. Debug builds have the application id `dev.ezber.app.debug` (the suffix is set in `tauri.android.conf.json`, which the Tauri CLI writes into `build.gradle.kts` at each build), so they never share a store with a release build.
- **Uninstall the debug app installed before sync existed**, with `adb uninstall dev.ezber.app.debug` (without `-k`), before installing this one: its store was a copy pushed from the desktop and keeps the desktop's device id, and syncing it would merge that copy's events into the desktop's log as if the desktop had written them. Uninstalling deletes that store, and any reviews made on the phone with it. Nothing in the app tells such a store from a legitimate one.
- **Install, launch, set up.** With USB debugging on and the phone attached: `adb install -r <apk>`, launch Ezber, and fill in Home's Sync block. The phone should run a build from the same commit as the desktop, or a later one: an older build keeps events of kinds it does not know and says to update.
- **The phone's debug build syncs** without `EZBER_SYNC_ALLOW`: its store is in its own private directory and is never a copy. A store copied onto a phone by hand (as the retired push script did) would carry the desktop's `sync.json` and device id, and sync as the desktop.
- **Sync on the phone** runs at start, each time Home is shown, on Sync now, after answers (at most every 30 s) and as the app goes to the background, in Rust (no WebView networking). `sync.json`, which holds what signs in and the account's key, is in the store's directory, which neither backup nor device transfer copies.
- **Logs.** `adb logcat -s ezber` shows the app's own lines and anything else the process writes to stdout or stderr (Chromium's warnings among them); `Tauri/Console` shows the page's console. Each card shown logs `Tauri/Console` errors "Blocked script execution in 'about:srcdoc' because the document's frame is sandboxed": that is the card frame's sandbox refusing the scripts Tauri injects into every frame (wry registers them on Android for all frames, whatever Tauri asks), expected and harmless. A real CSP report reads `[csp] … blocked …` instead.
- **Privacy.** A debuggable app's private directory, the store included, can be read by anyone with USB-debugging access to the phone (`adb shell run-as`).
- **The Android project** in `app/src-tauri/gen/android` was generated by `tauri android init` after the id was set in `tauri.android.conf.json` (so its namespace, `applicationId` and Kotlin package carry `dev.ezber.app`), and is checked in. Our changes to it: `MainActivity.kt` (keeping the page clear of the system bars and the keyboard), `allowBackup="false"` and `res/xml/data_extraction_rules.xml` in the manifest (no backup and no transfer to a new device: a copy would write as the same device, and would carry the sync credentials and the account's key), and the debug build's `.debug` suffix in `app/build.gradle.kts`, which the Tauri CLI rewrites from `tauri.android.conf.json` at each build.
