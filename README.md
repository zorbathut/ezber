# Ezber

A spaced-repetition program for memorising a lot, meant as a better Anki. It is in early development.

What sets it apart from Anki, by design:

- **Time is continuous.** Reviews are timestamped exactly and the memory model (FSRS-7) works on real elapsed time, so there is no day rollover and no daily batch. "Due" is a question asked of the model at any moment, not a stored date.
- **No daily quota.** A study session hands you the next thing worth reviewing, reviews and new cards mixed, until you stop.
- **The review log is kept whole.** Every review is an event in an append-only log that records what was shown, when, how it was answered, and what the scheduler knew and chose. Old data always loads.
- **Few settings.** What can be fitted from history or observed from behaviour is not a setting.
- **Anki import.** A closed Anki collection is read without being changed and kept whole as a snapshot. Decks are handed over one at a time, and only in one direction for now.
- **Sync encrypted on the device.** The server stores only ciphertext and never sees a password.

`DESIGN.md` gives the reasoning, the evidence for each claim, the decisions still open, and what has been built so far.

## Layout

| Path | What it is |
|---|---|
| `core/` | `ezber-core`, the Rust library: store and event log, Anki import, card rendering, memory model, scheduler, review session. No UI, wall clock or fixed paths. |
| `cli/` | `ezber-cli`, a command-line front end to the core. |
| `app/` | The desktop app: a Tauri shell (`src-tauri/`) over the core, with a Svelte and TypeScript front end (`src/`). It also builds for Android. |
| `sync/` | `ezber-sync`, the client side of sync, including the on-device encryption. |
| `server/` | `ezber-server`, the sync server. `server/README.md` covers deployment and what the operator can see. |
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
cargo run -p ezber-cli -- import --data-dir ~/ezber-store --collection "path/to/collection.anki2"
cargo run -p ezber-cli -- status --data-dir ~/ezber-store
cargo run -p ezber-cli -- fit --data-dir ~/ezber-store     # or model-default, for a short history
cargo run -p ezber-cli -- --help
```

**The desktop app.** A development build will not start without `EZBER_DATA_DIR`, so it never touches real data. Point it at a scratch store:

```bash
cd app
EZBER_DATA_DIR=/path/to/scratch-store npx tauri dev
```

A release build uses `EZBER_DATA_DIR` if it is set and otherwise `$XDG_DATA_HOME/ezber` (by default `~/.local/share/ezber`).

**Copies of a store that syncs.** A store set up to sync holds its credentials and the account's key in `sync.json`, and a copy of it syncs as the original. Remove `sync.json` from any scratch copy before using it. Development builds of the app sync only when `EZBER_SYNC_ALLOW=1` is set.

**Sync and Android.** `server/README.md` explains how to run the server and add users. `CLAUDE.md` covers setting up devices, the Android build, and the precautions for each.

## License

MIT; see `LICENSE`. The Gradle wrapper files under `app/src-tauri/gen/android/` are Gradle's, under the Apache License 2.0.
