#!/usr/bin/env bash
# Runs the app's self-drive `sync` script (`app/src/selfdrive.ts`) against a throwaway `shuhari-server`: `scripts/selfdrive-sync.sh <absolute shots dir>`. Builds the server and the command-line tool; the app must be built for self-driving first (`app/src-tauri/src/selfdrive.rs` says how), at `target/selfdrive/debug/shuhari-app`.
#
# Everything lives in a temporary directory under `target/selfdrive/`, deleted at the end: the server's data, with a user whose setup code this script passes to the page and throwaway passwords made from the port (`selfdriveSyncPassword`), a fresh store, and a command-line device of the same user's. The server listens on 127.0.0.1 only. As the page's snapshots appear in the shots directory, this script changes the server: after `sync-synced` it puts a record no device could have written on it, signed in with the store's `auth`; after `sync-records-unreadable` it changes the password from the command-line device; after `sync-password-changed` it stops it. The app runs under its own Xvfb display from :120 up. Exits with the app's status: 1 when the script failed, and 1 when a password, the setup code, an `auth` or the account's key appears in the app's or the server's output, which are kept in the shots directory.
set -euo pipefail

repo=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
shots=${1:?usage: $0 <absolute shots dir>}
[[ "$shots" = /* ]] || { echo "selfdrive-sync.sh: give the shots directory as an absolute path" >&2; exit 2; }
mkdir -p "$shots"
app="$repo/target/selfdrive/debug/shuhari-app"
[ -x "$app" ] || { echo "selfdrive-sync.sh: no $app; build it as app/src-tauri/src/selfdrive.rs says" >&2; exit 2; }
cargo build --quiet --manifest-path "$repo/Cargo.toml" -p shuhari-server -p shuhari-cli
server="$repo/target/debug/shuhari-server"
cli="$repo/target/debug/shuhari-cli"

# Under the self-drive build, never in /tmp: a small RAM disk shared by every session on this machine.
mkdir -p "$repo/target/selfdrive"
work=$(mktemp -d "$repo/target/selfdrive/sync-work.XXXXXX")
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
base="http://127.0.0.1:$port"
# The passwords as the page makes them (`selfdriveSyncPassword`).
password() { printf 'selfdrive-sync-password-%s-%s' "$port" "$1"; }
password first >"$work/password-first"
password changed >"$work/password-changed"
# Everything secret, one per line, to look for in the output at the end.
secrets="$work/secrets"
for which in first changed page; do password "$which" >>"$secrets"; echo >>"$secrets"; done
added=$("$server" user add --data-dir "$work/server" "$user")
code=${added%%$'\n'*}
printf '%s\n' "$code" "$(printf '%s' "$code" | tr -cd '[:alnum:]' | tr '[:upper:]' '[:lower:]')" >>"$secrets"
"$server" serve --data-dir "$work/server" --listen "127.0.0.1:$port" >"$shots/server.log" 2>&1 &
server_pid=$!
# Any answer will do (with no account set up, every request is refused): the server is up.
for _ in $(seq 100); do
    curl -s -o /dev/null "$base/v1/info" && break
    sleep 0.1
done
curl -s -o /dev/null "$base/v1/info" || fail "the server did not come up"

# A development build syncs only when allowed for the run; the store is fresh, as the script refuses one already set up to sync.
SHUHARI_SYNC_ALLOW=1 SHUHARI_DATA_DIR="$work/store" SHUHARI_SELFDRIVE="sync:port=$port:code=$code" SHUHARI_SELFDRIVE_SHOTS="$shots" WEBKIT_DISABLE_COMPOSITING_MODE=1 \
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

# A field of the sync settings in data directory `$1` (the store's, written anew each time it joins or changes the password; or the command-line device's); noted among the secrets.
settings_secret() {
    local value
    value=$(python3 -I -c 'import json, sys; print(json.load(open(sys.argv[1]))[sys.argv[2]])' "$1/sync.json" "$2")
    printf '%s\n' "$value" >>"$secrets"
    printf '%s' "$value"
}

shot_wait sync-synced
auth=$(settings_secret "$work/store" auth)
settings_secret "$work/store" master_key >/dev/null
# curl reads the credentials from a file, never from its command line.
printf 'user = "%s:%s"\n' "$user" "$auth" >"$work/curl.conf"
junk=$(head -c 296 /dev/urandom | base64 -w0)
# A write names the mailbox it is meant for, as the server's info gives it.
mailbox_id=$(curl -sf -K "$work/curl.conf" "$base/v1/info" | python3 -I -c 'import json, sys; print(json.load(sys.stdin)["mailbox_id"])') || fail "the server gave no mailbox id"
curl -sf -K "$work/curl.conf" -X POST -H 'Content-Type: application/json' \
    --data "[{\"event_id\":\"selfdrive-junk-$(date +%s%3N)\",\"record\":\"$junk\"}]" \
    "$base/v1/events?mailbox_id=$mailbox_id" >/dev/null || fail "the server did not take the junk record"
shot_wait sync-records-unreadable
# Another device of the user's, on the command line, changes the password: the server no longer takes the app's.
"$cli" sync-setup --data-dir "$work/cli" --server "$base" --user "$user" --password-file "$work/password-first" >"$work/cli.log" 2>&1 || fail "the command-line device did not join: $(cat "$work/cli.log")"
"$cli" sync-password --data-dir "$work/cli" --new-password-file "$work/password-changed" >>"$work/cli.log" 2>&1 || fail "the command-line device did not change the password: $(cat "$work/cli.log")"
# The store signs in again with the same password, so with the same `auth`.
settings_secret "$work/cli" auth >/dev/null
shot_wait sync-signed-in-again
shot_wait sync-password-changed
settings_secret "$work/store" auth >/dev/null
kill "$server_pid"
wait "$server_pid" || true
server_pid=
status=0
wait "$app_pid" || status=$?
app_pid=
# Nothing secret in what the app and the server printed (the snapshots' descriptions are in the app's).
while IFS= read -r secret; do
    [ -n "$secret" ] || continue
    if grep -qF -- "$secret" "$shots/app.log" "$shots/server.log"; then
        echo "selfdrive-sync.sh: a secret appears in the app's or the server's output" >&2
        status=1
    fi
done <"$secrets"
echo "selfdrive-sync.sh: the app exited with $status; snapshots and logs in $shots" >&2
exit "$status"
