#!/usr/bin/env bash
# Build an unsigned iPhone host, or run a test-only host on a disposable simulator.
set -euo pipefail
cd "$(dirname "$0")/../../.."
case "${1:-test}" in
  device) sdk=iphoneos; rust=aarch64-apple-ios; swift=arm64-apple-ios18.0; extra=() ;;
  test) sdk=iphonesimulator; rust=aarch64-apple-ios-sim; swift=arm64-apple-ios18.0-simulator
        extra=(-D KHOR_SIM_TEST apps/mobile/ios/Tests/SimulatorTests.swift) ;;
  *) echo "Usage: $0 [test|device]" >&2; exit 2 ;;
esac
root="${CARGO_TARGET_DIR:-$PWD/target}"
app="$root/khor-ios/$sdk/KhorTerminal.app"
mkdir -p "$app"
export IPHONEOS_DEPLOYMENT_TARGET=18.0
cargo build --locked --target "$rust" -p khor-mobile-ffi
header=apps/mobile-ffi/include/khor_mobile_ffi.h
sdkroot="$(xcrun --sdk "$sdk" --show-sdk-path)"
xcrun --sdk "$sdk" clang -x c -fsyntax-only -isysroot "$sdkroot" -target "$swift" -include "$header" - <<'C'
_Static_assert(KHOR_MOBILE_ABI_VERSION == 2, "mobile ABI version");
_Static_assert(sizeof(KhorMobileFrame) == 32, "mobile frame layout");
_Static_assert(sizeof(KhorMobilePage) == 1032, "mobile page layout");
C
xcrun --sdk "$sdk" swiftc -parse-as-library -swift-version 6 -warnings-as-errors \
  -sdk "$sdkroot" -target "$swift" -import-objc-header "$header" \
  apps/mobile/ios/Sources/*.swift apps/mobile/ios/Host.swift ${extra[@]+"${extra[@]}"} \
  "$root/$rust/debug/libkhor_mobile_ffi.a" -o "$app/KhorTerminal"
cp apps/mobile/ios/Info.plist "$app/Info.plist"
plutil -lint "$app/Info.plist"
if [[ "$sdk" == iphoneos ]]; then
  echo "Unsigned device build: $app"
  exit 0
fi
codesign --force --sign - "$app"
sim="$(xcrun simctl create "Khor-P45-$$" "${KHOR_SIM_DEVICE:-iPhone 17e}")"
trap 'xcrun simctl shutdown "$sim" >/dev/null 2>&1 || true; xcrun simctl delete "$sim"' EXIT
xcrun simctl bootstatus "$sim" -b
xcrun simctl install "$sim" "$app"
python3 apps/mobile/ios/Tests/pty_smoke.py "$sim" "$root/khor-ios/evidence"
