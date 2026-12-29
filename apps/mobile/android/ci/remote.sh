#!/usr/bin/env bash
# Source only after building the offline probe. This APK has a distinct
# package, private app directory and key. The offline probe never dials out.
set -euo pipefail
remote="$target/remote"
cargo build --locked --target "$triple" -p khor-mobile-transport --features native
native="$CARGO_TARGET_DIR/$triple/debug/libkhor_mobile_transport.a"
[[ -s "$native" ]] || die "Missing Android mobile transport archive"
link_jni "$remote" "$android/common/transport.c"
package_apk "$remote" remote
app="$target/app"
mkdir -p "$app/apk/lib/x86_64"
cp "$remote/apk/lib/x86_64/libkhor_terminal.so" "$app/apk/lib/x86_64/"
package_apk "$app" app
unset GHOSTTY_VT_LIB_DIR GHOSTTY_VT_LIB_SHA256
# Existing task, policy and terminal implementations, on the runner's
# loopback interface. No release binaries or real device stores are used.
cargo build --locked --no-default-features -p khor-cli -p khor-node -p khor-session-host --features khor-cli/tasks
