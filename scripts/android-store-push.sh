#!/usr/bin/env bash
# Copies a desktop store onto a phone (or the emulator) for the debug Android app: `scripts/android-store-push.sh <store dir> [--replace] [--package <id>]`, with one device attached over adb (or `ANDROID_SERIAL` naming one). The package is the debug app's, `dev.ezber.app.debug`, by default.
#
# A throwaway copy for trying the app out: it keeps the desktop's device id, so the phone's events must never be merged back into the desktop's log. Install the app first, push, then launch it: a first launch creates an empty store of its own, which only `--replace` overwrites.
#
# The copy is the log, the index (the efficiency table and the Anki index, so the phone starts without rebuilding them), the snapshots and the media; the lock, `tmp/` and `backups/` stay behind. Any other entry in the store is refused, a SQLite journal beside the log above all. The store is held locked for the whole copy, so the desktop app must be closed; the app on the device is stopped only once the lock is held. The copy is streamed as one tar through `adb shell` (which waits for the device's tar and returns its status) into the app's private directory, to `ezber.incoming/`, checked file by file by SHA-256 against the source, and only then swapped in for `ezber/`. A store it replaces is set aside as `ezber.replaced/` and deleted only once the copy is in place; if the swap fails it is put back, and a run that finds one set aside refuses and says how to recover it.
set -euo pipefail

usage="usage: $0 <store dir> [--replace] [--package <id>]"
store=
replace=false
package=dev.ezber.app.debug
args=("$@")
while [ $# -gt 0 ]; do
    case "$1" in
    --replace) replace=true ;;
    --package)
        [ $# -ge 2 ] || { echo "$usage" >&2; exit 2; }
        package=$2
        shift
        ;;
    -*) echo "$usage" >&2; exit 2 ;;
    *)
        [ -z "$store" ] || { echo "$usage" >&2; exit 2; }
        store=$1
        ;;
    esac
    shift
done
[ -n "$store" ] || { echo "$usage" >&2; exit 2; }

fail() {
    echo "android-store-push.sh: $*" >&2
    exit 1
}

store=$(cd "$store" && pwd) || fail "no directory $store"
[ -f "$store/ezber.db" ] || fail "$store holds no store (no ezber.db)"
[ -f "$store/lock" ] || fail "$store has no lock file, so whether a program has it open cannot be told"

# What is copied, what stays behind, and nothing else (`StorePaths` in core/src/store.rs names a store's entries).
copied=()
for entry in "$store"/* "$store"/.[!.]*; do
    [ -e "$entry" ] || continue
    name=$(basename "$entry")
    case "$name" in
    ezber.db | index.db | media | media-manifests | snapshots) copied+=("$name") ;;
    lock | tmp | backups) ;;
    *) fail "$store holds $name, which this script does not know how to copy; a journal beside ezber.db means a program has it open or crashed while writing" ;;
    esac
done

# The lock is held by flock(1) itself, which runs this script again with the lock's descriptor closed (`-o`), so that nothing the copy starts (an adb server above all) can keep the store locked after the script ends. The script ends with flock, whichever way it ends.
if [ -z "${EZBER_PUSH_LOCKED:-}" ]; then
    command -v adb >/dev/null || fail "adb is not on the PATH: source scripts/android-env.sh first"
    status=0
    EZBER_PUSH_LOCKED=1 flock -n -o -E 75 "$store/lock" "$0" "${args[@]}" || status=$?
    [ "$status" -ne 75 ] || fail "$store is locked: close the Ezber app (or command) that has it open"
    exit "$status"
fi

# One device, ready.
if [ -z "${ANDROID_SERIAL:-}" ]; then
    adb start-server >/dev/null 2>&1 || fail "the adb server does not start"
    devices=$(adb devices | awk 'NR > 1 && NF >= 2')
    ready=$(printf '%s\n' "$devices" | awk '$2 == "device"' | grep -c . || true)
    if [ "$ready" -eq 0 ]; then
        [ -z "$devices" ] || printf '%s\n' "$devices" >&2
        fail "no device ready over adb (none attached, or one not authorised: see above)"
    fi
    [ "$ready" -eq 1 ] || fail "$ready devices attached; set ANDROID_SERIAL to the one to copy to"
fi

# Runs `script` on the device as the app, in its private directory: `run-as` works for a debuggable app only. adb joins its arguments into one command line for the device's shell, so the script goes as one single-quoted word. `adb shell` returns the script's exit status, and its standard input reaches the script byte for byte.
device() {
    local quoted
    quoted=$(printf '%s' "$1" | sed "s/'/'\\\\''/g")
    adb shell "run-as $package sh -c '$quoted'"
}

adb shell am force-stop "$package" || fail "cannot stop $package"
[ "$(device 'echo ok' | tr -d '\r')" = ok ] || fail "cannot run as $package: is the debug app installed?"
if [ "$(device 'if [ -e ezber.replaced ]; then echo set-aside; fi' | tr -d '\r')" = set-aside ]; then
    fail "the device holds ezber.replaced, a store an earlier push set aside and did not finish replacing. If ezber/ is missing, put it back with: adb shell run-as $package mv ezber.replaced ezber. If ezber/ is the copy you wanted, delete the old store with: adb shell run-as $package rm -r ezber.replaced"
fi
if [ "$(device 'if [ -e ezber/ezber.db ]; then echo present; fi' | tr -d '\r')" = present ]; then
    $replace || fail "the device already has a store for $package; pass --replace to overwrite it"
fi

# The newest event says which build last wrote the store. Read with SQLite itself, which ignores the store's lock (an Ezber program would be refused it, as flock holds it).
client=$(sqlite3 -readonly "$store/ezber.db" "SELECT coalesce(json_extract(payload, '\$.client.name'), '?') || ' ' || coalesce(json_extract(payload, '\$.client.version'), '?') || ', build ' || coalesce(json_extract(payload, '\$.client.build'), 'not named') FROM event ORDER BY seq DESC LIMIT 1") || fail "cannot read the newest event of $store/ezber.db"

# Each copied file's SHA-256 and path, sorted: the source and the copy must list alike.
hashes_local=$(cd "$store" && find "${copied[@]}" -type f -exec sha256sum {} + | LC_ALL=C sort) || fail "cannot hash the store"
files=$(printf '%s\n' "$hashes_local" | grep -c .)
bytes=$(cd "$store" && find "${copied[@]}" -type f -printf '%s\n' | awk '{ total += $1 } END { print total + 0 }')

# Room for the copy, and for the store it replaces until the swap.
free_kb=$(device 'df -k .' | tr -d '\r' | awk 'NR == 2 { print $4 }')
[[ "$free_kb" =~ ^[0-9]+$ ]] || fail "cannot read the device's free space"
needed_kb=$((bytes / 1024 + 10240))
[ "$free_kb" -gt "$needed_kb" ] || fail "the device has ${free_kb} KiB free and the copy needs ${needed_kb} KiB"

echo "copying $files files, $bytes bytes, from $store to $package" >&2
device 'rm -rf ezber.incoming && mkdir -m 700 ezber.incoming' || fail "cannot make ezber.incoming afresh"
tar -C "$store" -cf - "${copied[@]}" | device 'tar -xf - -C ezber.incoming' || fail "the copy failed; what arrived is left in ezber.incoming"
hashes_device=$(device "cd ezber.incoming && find ${copied[*]} -type f -exec sha256sum {} +" | tr -d '\r' | LC_ALL=C sort) || fail "cannot hash the copy"
if [ "$hashes_device" != "$hashes_local" ]; then
    diff <(printf '%s\n' "$hashes_local") <(printf '%s\n' "$hashes_device") >&2 || true
    fail "the copy on the device differs from the store (above: < the store, > the device); it is left in ezber.incoming"
fi

# The swap: the old store aside, the copy in, and the old store back if the copy cannot go in.
device 'if [ -e ezber ]; then mv ezber ezber.replaced || exit 1; fi; if ! mv ezber.incoming ezber; then if [ -e ezber.replaced ]; then mv ezber.replaced ezber; fi; exit 1; fi' || fail "cannot put the copy in place; the device's store is as it was (or, if that too failed, in ezber.replaced)"
# The copy in place, file for file, before the old store goes.
listing_device=$(device "cd ezber && find ${copied[*]} -type f | wc -l" | tr -d '\r ') || fail "cannot list the copy in place; the old store is kept in ezber.replaced"
[ "$listing_device" = "$files" ] || fail "the copy in place has $listing_device files, not $files; the old store is kept in ezber.replaced"
device 'rm -rf ezber.replaced' || fail "the copy is in place, but the old store in ezber.replaced could not be deleted"

echo "pushed $files files, $bytes bytes, to $package, each checked by SHA-256"
echo "the newest event in the store was written by $client"
echo "warning: the app on the device must be built from the same commit as the desktop build that last wrote this store (or a later one); an older build may refuse the store or misread it"
