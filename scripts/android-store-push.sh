#!/usr/bin/env bash
# Copies a desktop store onto a phone (or the emulator) for the debug Android app: `scripts/android-store-push.sh <store dir> [--replace] [--package <id>]`, with one device attached over adb. The package is the debug app's, `dev.ezber.app.debug`, by default.
#
# A throwaway copy for trying the app out: it keeps the desktop's device id, so the phone's events must never be merged back into the desktop's log. Install the app first, push, then launch it: a first launch creates an empty store of its own, which only `--replace` overwrites.
#
# The copy is the log, the index (the efficiency table and the Anki index, so the phone starts without rebuilding them), the snapshots and the media; the lock, `tmp/` and `backups/` stay behind. Any other entry in the store is refused, a SQLite journal beside the log above all. The store is held locked for the whole copy, so the desktop app must be closed; the app on the device is stopped first. The copy is streamed through adb into the app's private directory, to `ezber.incoming/`, checked file by file against the source, and only then renamed to `ezber/`.
set -euo pipefail

usage="usage: $0 <store dir> [--replace] [--package <id>]"
store=
replace=false
package=dev.ezber.app.debug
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

# Runs `script` on the device as the app, in its private directory: `run-as` works for a debuggable app only. adb joins its arguments into one command line for the device's shell, so the script goes as one single-quoted word. `adb shell` returns the script's exit status.
device() {
    local quoted
    quoted=$(printf '%s' "$1" | sed "s/'/'\\\\''/g")
    adb shell "run-as $package sh -c '$quoted'"
}

adb get-state >/dev/null || fail "no device attached"
adb shell am force-stop "$package" || fail "cannot stop $package"
[ "$(device 'echo ok' | tr -d '\r')" = ok ] || fail "cannot run as $package: is the debug app installed?"
if [ "$(device 'if [ -e ezber/ezber.db ]; then echo present; else echo absent; fi' | tr -d '\r')" != absent ]; then
    $replace || fail "the device already has a store for $package; pass --replace to overwrite it"
fi

# The newest event says which build last wrote the store. Read with SQLite itself, which ignores the store's lock (an Ezber program would be refused it, as this script holds it).
newest_client() {
    sqlite3 -readonly "$store/ezber.db" "SELECT coalesce(json_extract(payload, '\$.client.name'), '?') || ' ' || coalesce(json_extract(payload, '\$.client.version'), '?') || ', build ' || coalesce(json_extract(payload, '\$.client.build'), 'not named') FROM event ORDER BY seq DESC LIMIT 1"
}

# Each copied file's size and path, sorted: the source and the copy must list alike.
listing_local() {
    (cd "$store" && find "${copied[@]}" -type f -exec stat -c '%s %n' {} + | LC_ALL=C sort)
}
listing_device() {
    device "cd ezber.incoming && find ${copied[*]} -type f -exec stat -c '%s %n' {} +" | tr -d '\r' | LC_ALL=C sort
}

{
    flock -n 9 || fail "$store is locked: close the Ezber app (or command) that has it open"
    client=$(newest_client) || fail "cannot read the newest event of $store/ezber.db"
    local_listing=$(listing_local)
    files=$(printf '%s\n' "$local_listing" | grep -c .)
    bytes=$(printf '%s\n' "$local_listing" | awk '{ total += $1 } END { print total + 0 }')

    # Room for the copy, and for the store it replaces until the rename.
    free_kb=$(device 'df -k .' | tr -d '\r' | awk 'NR == 2 { print $4 }')
    [[ "$free_kb" =~ ^[0-9]+$ ]] || fail "cannot read the device's free space"
    needed_kb=$((bytes / 1024 + 10240))
    [ "$free_kb" -gt "$needed_kb" ] || fail "the device has ${free_kb} KiB free and the copy needs ${needed_kb} KiB"

    device 'rm -rf ezber.incoming && mkdir -m 700 ezber.incoming' || fail "cannot make ezber.incoming afresh"
    echo "copying $files files, $bytes bytes, from $store to $package" >&2
    tar -C "$store" -cf - "${copied[@]}" | adb exec-in run-as "$package" tar -xf - -C ezber.incoming || fail "the copy failed"
    # `adb exec-in` may not report the remote status, so the copy is checked on its own.
    device_listing=$(listing_device) || fail "cannot list the copy"
    if [ "$device_listing" != "$local_listing" ]; then
        diff <(printf '%s\n' "$local_listing") <(printf '%s\n' "$device_listing") >&2 || true
        fail "the copy on the device differs from the store (above: < the store, > the device); it is left in ezber.incoming"
    fi
    device 'rm -rf ezber.replaced && if [ -e ezber ]; then mv ezber ezber.replaced; fi && mv ezber.incoming ezber && rm -rf ezber.replaced' || fail "cannot put the copy in place"
} 9<"$store/lock"

echo "pushed $files files, $bytes bytes, to $package"
echo "the newest event in the store was written by $client"
echo "warning: the app on the device must be built from the same commit as the desktop build that last wrote this store (or a later one); an older build may refuse the store or misread it"
