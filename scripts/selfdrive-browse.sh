#!/usr/bin/env bash
# Runs the app's self-drive `browse` script (`app/src/selfdrive.ts`) on a throwaway store: `scripts/selfdrive-browse.sh <absolute shots dir>`. Builds the command-line tool and writes the scene (`selfdrive_scene_browse_write` in `app/src-tauri/tests/selfdrive_scene.rs`: the stage4 collection, a picture on its learned card's back and 30 more cards in a deck not handed over); the app must be built for self-driving first (`app/src-tauri/src/selfdrive.rs` says how), at `target/selfdrive/debug/shuhari-app`.
#
# Everything but the snapshots and the app's log lives in a temporary directory under `target/selfdrive/`, deleted at the end: the scene, and a fresh store into which the collection is imported, its Turkish deck handed over and the library's default parameters put in use. The store is never set up to sync, and the run does not allow syncing. The app runs under its own Xvfb display from :120 up, for at most five minutes. Exits with the app's status: 1 when the script failed.
set -euo pipefail

repo=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
shots=${1:?usage: $0 <absolute shots dir>}
[[ "$shots" = /* ]] || { echo "selfdrive-browse.sh: give the shots directory as an absolute path" >&2; exit 2; }
mkdir -p "$shots"
app="$repo/target/selfdrive/debug/shuhari-app"
[ -x "$app" ] || { echo "selfdrive-browse.sh: no $app; build it as app/src-tauri/src/selfdrive.rs says" >&2; exit 2; }
cargo build --quiet --manifest-path "$repo/Cargo.toml" -p shuhari-cli
cli="$repo/target/debug/shuhari-cli"

# Under the self-drive build, never in /tmp: a small RAM disk shared by every session on this machine.
mkdir -p "$repo/target/selfdrive"
work=$(mktemp -d "$repo/target/selfdrive/browse-work.XXXXXX")
trap 'rm -rf "$work"' EXIT

SHUHARI_SELFDRIVE_SCENE_OUT="$work/scene" cargo test --quiet --manifest-path "$repo/Cargo.toml" -p shuhari-app --test selfdrive_scene -- --ignored --exact selfdrive_scene_browse_write >"$work/scene.log" 2>&1 || { cat "$work/scene.log" >&2; exit 1; }
"$cli" import --data-dir "$work/store" --collection "$work/scene/collection.anki2" >"$work/cli.log" 2>&1 || { cat "$work/cli.log" >&2; exit 1; }
"$cli" handover --data-dir "$work/store" --deck 1700000000001 >>"$work/cli.log" 2>&1 || { cat "$work/cli.log" >&2; exit 1; }
"$cli" model-default --data-dir "$work/store" >>"$work/cli.log" 2>&1 || { cat "$work/cli.log" >&2; exit 1; }

status=0
SHUHARI_DATA_DIR="$work/store" SHUHARI_SELFDRIVE="browse" SHUHARI_SELFDRIVE_SHOTS="$shots" WEBKIT_DISABLE_COMPOSITING_MODE=1 \
    timeout 300 xvfb-run -a -n 120 "$app" >"$shots/app.log" 2>&1 || status=$?
echo "selfdrive-browse.sh: the app exited with $status; snapshots and the app's log in $shots" >&2
exit "$status"
