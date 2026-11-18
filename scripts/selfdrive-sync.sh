#!/usr/bin/env bash
# Runs the app's self-drive `sync` script (`app/src/selfdrive.ts`) against a throwaway `ezber-server`: `scripts/selfdrive-sync.sh <absolute shots dir>`. Builds the server; the app must be built for self-driving first (`app/src-tauri/src/selfdrive.rs` says how), at `target/selfdrive/debug/ezber-app`.
#
# Everything lives in a temporary directory, deleted at the end: the server's data, with a user the script signs in as and a throwaway password made from the port (`selfdriveSyncPassword`), and a fresh store. The server listens on 127.0.0.1 only. As the page's snapshots appear in the shots directory, this script changes the server: after `sync-synced` it puts an event of a kind no version knows on it, after `sync-warning` it stops it. The app runs under its own Xvfb display from :120 up. Exits with the app's status: 1 when the script failed. The app's and the server's output are kept in the shots directory.
set -euo pipefail

repo=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
shots=${1:?usage: $0 <absolute shots dir>}
[[ "$shots" = /* ]] || { echo "selfdrive-sync.sh: give the shots directory as an absolute path" >&2; exit 2; }
mkdir -p "$shots"
app="$repo/target/selfdrive/debug/ezber-app"
[ -x "$app" ] || { echo "selfdrive-sync.sh: no $app; build it as app/src-tauri/src/selfdrive.rs says" >&2; exit 2; }
cargo build --quiet --manifest-path "$repo/Cargo.toml" -p ezber-server
server="$repo/target/debug/ezber-server"

work=$(mktemp -d)
server_pid=
app_pid=
cleanup() {
    [ -z "$server_pid" ] || kill "$server_pid" 2>/dev/null || true
    [ -z "$app_pid" ] || kill "$app_pid" 2>/dev/null || true
    rm -rf "$work"
}
trap cleanup EXIT
fail() {
    echo "selfdrive-sync.sh: $*" >&2
    exit 1
}

port=$(python3 -I -c 'import socket; s = socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1])')
user=selfdrive
printf 'selfdrive-sync-password-%s\n' "$port" >"$work/password"
# curl reads the credentials from a file, never from its command line.
printf 'user = "%s:selfdrive-sync-password-%s"\n' "$user" "$port" >"$work/curl.conf"
"$server" user add --data-dir "$work/server" "$user" --password-file "$work/password"
"$server" serve --data-dir "$work/server" --listen "127.0.0.1:$port" >"$shots/server.log" 2>&1 &
server_pid=$!
for _ in $(seq 100); do
    curl -sf -K "$work/curl.conf" "http://127.0.0.1:$port/v1/info" >/dev/null && break
    sleep 0.1
done
curl -sf -K "$work/curl.conf" "http://127.0.0.1:$port/v1/info" >/dev/null || fail "the server did not come up"

# A development build syncs only when allowed for the run; the store is fresh, as the script refuses one already set up to sync.
EZBER_SYNC_ALLOW=1 EZBER_DATA_DIR="$work/store" EZBER_SELFDRIVE="sync:port=$port" EZBER_SELFDRIVE_SHOTS="$shots" WEBKIT_DISABLE_COMPOSITING_MODE=1 \
    xvfb-run -a -n 120 "$app" >"$shots/app.log" 2>&1 &
app_pid=$!

# Waits for the page's snapshot named `name`, while the app runs.
shot_wait() {
    for _ in $(seq 1200); do
        compgen -G "$shots/*-$1.png" >/dev/null && return 0
        kill -0 "$app_pid" 2>/dev/null || fail "the app ended before the snapshot $1; see $shots/app.log"
        sleep 0.1
    done
    fail "no snapshot $1 after two minutes; see $shots/app.log"
}

shot_wait sync-synced
now_ms=$(date +%s%3N)
curl -sf -K "$work/curl.conf" -X POST -H 'Content-Type: application/json' \
    --data "[{\"number\":1,\"event_id\":\"selfdrive-newer-$now_ms\",\"device_id\":\"selfdrive-newer-device\",\"format_version\":1,\"time_ms\":$now_ms,\"utc_offset_minutes\":0,\"kind\":\"selfdrive-newer-kind\",\"payload\":\"{}\"}]" \
    "http://127.0.0.1:$port/v1/events" >/dev/null || fail "the server did not take the event of a newer kind"
shot_wait sync-warning
kill "$server_pid"
wait "$server_pid" || true
server_pid=
status=0
wait "$app_pid" || status=$?
app_pid=
echo "selfdrive-sync.sh: the app exited with $status; snapshots and logs in $shots" >&2
exit "$status"
