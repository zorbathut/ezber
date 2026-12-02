# Sets up a shell for building and testing the Android app: the SDK, NDK, JDK, Gradle and emulator homes under one directory, `$SHUHARI_ANDROID_ROOT` (default `~/Android`), and the NDK's linkers for cargo's Android targets. Source it (`source scripts/android-env.sh`); it changes nothing outside the shell it is sourced in.
#
# It sets nothing a desktop build reads: the optimised profile and the build id the Android app is built with are set only around that build, by `scripts/android-build.sh`, so that `cargo test` in the same shell builds as it always does.

android_root=${SHUHARI_ANDROID_ROOT:-$HOME/Android}
export ANDROID_HOME="$android_root/Sdk"
export ANDROID_SDK_ROOT="$ANDROID_HOME"
export JAVA_HOME="$android_root/jdk-17"
export GRADLE_USER_HOME="$android_root/gradle"
export ANDROID_AVD_HOME="$android_root/avd"
# The newest NDK installed.
NDK_HOME=$(find "$ANDROID_HOME/ndk" -mindepth 1 -maxdepth 1 -type d 2>/dev/null | sort -V | tail -n 1)
if [ -z "$NDK_HOME" ]; then
    echo "android-env.sh: no NDK under $ANDROID_HOME/ndk" >&2
    unset NDK_HOME android_root
    return 1
fi
export NDK_HOME ANDROID_NDK_HOME="$NDK_HOME"
export PATH="$JAVA_HOME/bin:$ANDROID_HOME/cmdline-tools/latest/bin:$ANDROID_HOME/platform-tools:$ANDROID_HOME/emulator:$PATH"

# For cargo run directly on an Android target (`cargo test --no-run`, `cargo clippy`): the Tauri CLI sets these itself. API level 24 is the app's minSdk.
android_bin="$NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin"
for android_triple in aarch64-linux-android x86_64-linux-android; do
    android_var=$(echo "$android_triple" | tr '[:lower:]-' '[:upper:]_')
    export "CC_${android_triple//-/_}=$android_bin/${android_triple}24-clang"
    export "CXX_${android_triple//-/_}=$android_bin/${android_triple}24-clang++"
    export "AR_${android_triple//-/_}=$android_bin/llvm-ar"
    export "CARGO_TARGET_${android_var}_LINKER=$android_bin/${android_triple}24-clang"
done
unset android_root android_bin android_triple android_var
