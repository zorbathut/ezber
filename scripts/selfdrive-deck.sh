#!/usr/bin/env bash
# Runs the app's self-drive `deck` script (`app/src/selfdrive.ts`) on a throwaway store: `scripts/selfdrive-deck.sh <absolute shots dir>`. Builds the command-line tool and writes the scene (`selfdrive_scene_deck_write` in `app/src-tauri/tests/selfdrive_scene.rs`: a collection and a deck package of its Turkish deck with one card left out and two added); the app must be built for self-driving first (`app/src-tauri/src/selfdrive.rs` says how), at `target/selfdrive/debug/shuhari-app`.
#
# Everything but the snapshots and the app's log lives in a temporary directory under `target/selfdrive/`, deleted at the end: the scene, and a fresh store into which the collection is imported and its Turkish deck handed over. The store is never set up to sync, and the run does not allow syncing. The app runs under its own Xvfb display from :120 up, for at most five minutes. Exits with the app's status: 1 when the script failed.
set -euo pipefail

repo=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
shots=${1:?usage: $0 <absolute shots dir>}
[[ "$shots" = /* ]] || { echo "selfdrive-deck.sh: give the shots directory as an absolute path" >&2; exit 2; }
mkdir -p "$shots"
app="$repo/target/selfdrive/debug/shuhari-app"
[ -x "$app" ] || { echo "selfdrive-deck.sh: no $app; build it as app/src-tauri/src/selfdrive.rs says" >&2; exit 2; }
cargo build --quiet --manifest-path "$repo/Cargo.toml" -p shuhari-cli
cli="$repo/target/debug/shuhari-cli"

# Under the self-drive build, never in /tmp: a small RAM disk shared by every session on this machine.
mkdir -p "$repo/target/selfdrive"
work=$(mktemp -d "$repo/target/selfdrive/deck-work.XXXXXX")
trap 'rm -rf "$work"' EXIT

SHUHARI_SELFDRIVE_SCENE_OUT="$work/scene" cargo test --quiet --manifest-path "$repo/Cargo.toml" -p shuhari-app --test selfdrive_scene -- --ignored --exact selfdrive_scene_deck_write >"$work/scene.log" 2>&1 || { cat "$work/scene.log" >&2; exit 1; }
"$cli" import --data-dir "$work/store" --collection "$work/scene/collection.anki2" >"$work/cli.log" 2>&1 || { cat "$work/cli.log" >&2; exit 1; }
"$cli" handover --data-dir "$work/store" --deck 1700000000001 >>"$work/cli.log" 2>&1 || { cat "$work/cli.log" >&2; exit 1; }

status=0
SHUHARI_DATA_DIR="$work/store" SHUHARI_SELFDRIVE="deck:package=$work/scene/deck.apkg:import=$work/scene/collection.anki2" SHUHARI_SELFDRIVE_SHOTS="$shots" WEBKIT_DISABLE_COMPOSITING_MODE=1 \
    timeout 300 xvfb-run -a -n 120 "$app" >"$shots/app.log" 2>&1 || status=$?
echo "selfdrive-deck.sh: the app exited with $status; snapshots and the app's log in $shots" >&2
exit "$status"
