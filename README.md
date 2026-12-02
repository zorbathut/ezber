# Shuhari

A spaced-repetition flashcard program, meant as a better Anki. It is in early development.

- **Flexible hours.** Shuhari allows you to do work whenever you want and do as much as you want. Instead of Anki's hard daily work gate, it tells you how useful the work currently is. If you've got time to burn it will let you keep working on the most useful stuff for a *very* long time; if you're busy, it will let you know when you should *really* put some time in.
- **Continuous updates.** No day rollover and no daily batch. If you work at 11pm, it won't have an entire new batch at 2am; if you work at 2am, it will have quite a lot more to do 20 hours later, even though it's the same "day".
- **Minimal tuning.** You're here to learn things, not to tinker with FSRS settings. Requires only the information it really *can't* figure out, then solves the rest on its own.
- **Optimized new card introduction.** Shuhari does not try to show you a fixed number of cards per day; the number of cards depends on how much time you're spending and how well you're doing. Shuhari doesn't overload you and it also doesn't let you slack. (As long as you keep using Shuhari. We can't force you to do that. That part's up to you.)
- **Anki import.** No export right now; pester me if you need it.
- **Online encrypted sync.** The server never sees your actual card data.

This is still experimental, but the author has been using it extensively.

The UI sucks butt though. Workin' on it.

There are *certainly* many missing features. Issues reporting them are appreciated.

## Layout

| Path | What it is |
|---|---|
| ``DESIGN.md` | The reasoning, the evidence for each claim, the decisions still open, and what has been built so far. |
| `core/` | `shuhari-core`, the Rust library: store and event log, Anki import, card rendering, memory model, scheduler, review session. No UI, wall clock or fixed paths. |
| `cli/` | `shuhari-cli`, a command-line front end to the core. |
| `app/` | The desktop app: a Tauri shell (`src-tauri/`) over the core, with a Svelte and TypeScript front end (`src/`). It also builds for Android. |
| `sync/` | `shuhari-sync`, the client side of sync, including the on-device encryption. |
| `server/` | `shuhari-server`, the sync server. `server/README.md` covers deployment and what the operator can see. |
| `research/` | The Python backtest package, its Rust FSRS driver, and frozen model parameters. |
| `corpus/` | Indexes of the reference material: papers, datasets, other SRS projects. The material itself is not in this repository. |
| `scripts/` | Android build scripts and a self-drive sync test. |

## Building and testing

You need a Rust toolchain that supports edition 2024, and Node.js for the app's front end. On Linux the app also needs WebKitGTK and the other libraries [Tauri lists](https://v2.tauri.app/start/prerequisites/).

The app's crate embeds the built front end, so build that first, from `app/`, and check and test it there:

```bash
npm install
npm run build
npm run check
npm test
```

Then, from the repository root:

```bash
cargo build
cargo test
```

`.github/workflows/ci.yml` runs all of this, with clippy, rustfmt and the research tests, on every push to `dev` and every pull request.

The research package, from `research/` (with [uv](https://docs.astral.sh/uv/)):

```bash
uv run pytest
```

## Running

**The command line.** Every command takes `--data-dir`, the absolute path of a store's directory. To import an Anki collection into a new store (Anki must be closed) and look at the result:

```bash
cargo run -p shuhari-cli -- import --data-dir ~/shuhari-store --collection "path/to/collection.anki2"
cargo run -p shuhari-cli -- status --data-dir ~/shuhari-store
cargo run -p shuhari-cli -- fit --data-dir ~/shuhari-store     # or model-default, for a short history
cargo run -p shuhari-cli -- --help
```

**The desktop app.** A development build will not start without `SHUHARI_DATA_DIR`, so it never touches real data. Point it at a scratch store:

```bash
cd app
SHUHARI_DATA_DIR=/path/to/scratch-store npx tauri dev
```

A release build uses `SHUHARI_DATA_DIR` if it is set and otherwise `$XDG_DATA_HOME/shuhari` (by default `~/.local/share/shuhari`). The project was called Ezber until 2026-12-01: a release build will not start while a store is still in the old folder, `$XDG_DATA_HOME/ezber` (`~/.local/share/ezber`), until it is moved to the new one, leaving a file in its place, as `CLAUDE.md` ("Switching from Ezber") lays out with the rest of the switch.

**Copies of a store that syncs.** A store set up to sync holds its credentials and the account's key in `sync.json`, and a copy of it syncs as the original. Remove `sync.json` from any scratch copy before using it. Development builds of the app sync only when `SHUHARI_SYNC_ALLOW=1` is set.

**Sync and Android.** `server/README.md` explains how to run the server and add users. `CLAUDE.md` covers setting up devices, the Android build, and the precautions for each.

## License

MIT; see `LICENSE`. The Gradle wrapper files under `app/src-tauri/gen/android/` are Gradle's, under the Apache License 2.0.
