#!/usr/bin/env bash
# Builds the debuggable Android app, signed with the debug key, as one APK for the given architectures: `scripts/android-build.sh [aarch64|x86_64 ...]`, by default aarch64 (a phone; x86_64 is the emulator). Prints the APK's path last.
#
# The build is Cargo's `dev` profile, which keeps the APK debuggable (needed for `run-as` and for the `.debug` application id), with our own crates optimised as the dependencies already are: unoptimised, the core is far too slow for a phone. Debug information is cut to line tables, which keeps backtraces readable at a fraction of the size. It builds in a target directory of its own, `target/android`, so that these settings never meet a desktop build's.
#
# Each event the app writes records `android-<commit>` as its build (`client.build`), with `-dirty` when the tree had changes, so that the phone's events can be told apart later.
set -euo pipefail

repo=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
# shellcheck source=android-env.sh
source "$repo/scripts/android-env.sh"

targets=("$@")
if [ ${#targets[@]} -eq 0 ]; then
    targets=(aarch64)
fi
target_args=()
for target in "${targets[@]}"; do
    target_args+=(--target "$target")
done

build_id="android-$(git -C "$repo" rev-parse --short=12 HEAD)"
if [ -n "$(git -C "$repo" status --porcelain)" ]; then
    build_id+="-dirty"
fi

export SHUHARI_BUILD_ID="$build_id"
export CARGO_PROFILE_DEV_OPT_LEVEL=2
export CARGO_PROFILE_DEV_DEBUG=line-tables-only
export CARGO_TARGET_DIR="$repo/target/android"

echo "android-build.sh: building $build_id for ${targets[*]}" >&2
cd "$repo/app"
npx tauri android build --debug --apk "${target_args[@]}"
apk="$repo/app/src-tauri/gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk"
ls -l "$apk" >&2
echo "$apk"
