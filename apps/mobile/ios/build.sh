#!/usr/bin/env bash
# Build an unsigned iPhone host, or run a test-only host on a disposable simulator.
set -euo pipefail
cd "$(dirname "$0")/../../.."
case "${1:-test}" in
  device-qa) sdk=iphoneos; rust=aarch64-apple-ios; swift=arm64-apple-ios18.0; extra=(-D KHOR_DEVICE_QA) ;;
  device) sdk=iphoneos; rust=aarch64-apple-ios; swift=arm64-apple-ios18.0; extra=() ;;
  simulator) sdk=iphonesimulator; rust=aarch64-apple-ios-sim; swift=arm64-apple-ios18.0-simulator
             extra=() ;;
  test) sdk=iphonesimulator; rust=aarch64-apple-ios-sim; swift=arm64-apple-ios18.0-simulator
        extra=(-D KHOR_SIM_TEST apps/mobile/ios/Tests/SimulatorTests.swift) ;;
  remote-device-qa-test) sdk=iphonesimulator; rust=aarch64-apple-ios-sim; swift=arm64-apple-ios18.0-simulator
        extra=(-D KHOR_REMOTE_TEST -D KHOR_DEVICE_QA apps/mobile/ios/Tests/RemoteTests.swift apps/mobile/ios/Tests/SlowInputTests.swift apps/mobile/ios/Tests/InterruptedInputTests.swift) ;;
  remote-test) sdk=iphonesimulator; rust=aarch64-apple-ios-sim; swift=arm64-apple-ios18.0-simulator
        extra=(-D KHOR_REMOTE_TEST apps/mobile/ios/Tests/RemoteTests.swift apps/mobile/ios/Tests/SlowInputTests.swift apps/mobile/ios/Tests/InterruptedInputTests.swift) ;;
  approval-test) sdk=iphonesimulator; rust=aarch64-apple-ios-sim; swift=arm64-apple-ios18.0-simulator
        extra=(-D KHOR_APPROVAL_TEST apps/mobile/ios/Tests/ApprovalTests.swift) ;;
  enroll-test) sdk=iphonesimulator; rust=aarch64-apple-ios-sim; swift=arm64-apple-ios18.0-simulator
        extra=(-D KHOR_ENROLL_TEST apps/mobile/ios/Tests/EnrollmentTests.swift) ;;
  enroll-relay-fixture) sdk=iphonesimulator; rust=aarch64-apple-ios-sim; swift=arm64-apple-ios18.0-simulator
        extra=(-D KHOR_ENROLL_TEST -D KHOR_ENROLL_RELAY_LAB apps/mobile/ios/Tests/EnrollmentTests.swift) ;;
  creator-test|creator-fixture) sdk=iphonesimulator; rust=aarch64-apple-ios-sim; swift=arm64-apple-ios18.0-simulator
        extra=(-D KHOR_DETACHED_TEST -D KHOR_CREATOR_TEST apps/mobile/ios/Tests/DetachedTests.swift) ;;
  artifact-refusal-test|artifact-refusal-fixture) sdk=iphonesimulator; rust=aarch64-apple-ios-sim; swift=arm64-apple-ios18.0-simulator
        extra=(-D KHOR_DETACHED_TEST -D KHOR_ARTIFACT_REFUSAL_TEST apps/mobile/ios/Tests/DetachedTests.swift apps/mobile/ios/Tests/ArtifactRefusalTests.swift) ;;
  detached-test|detached-blocked-test|detached-fixture) sdk=iphonesimulator; rust=aarch64-apple-ios-sim; swift=arm64-apple-ios18.0-simulator
        extra=(-D KHOR_DETACHED_TEST apps/mobile/ios/Tests/DetachedTests.swift) ;;
  task-test|task-fixture) sdk=iphonesimulator; rust=aarch64-apple-ios-sim; swift=arm64-apple-ios18.0-simulator
        extra=(-D KHOR_TASK_TEST apps/mobile/ios/Tests/TaskTests.swift) ;;
  task-handoff-fixture) sdk=iphonesimulator; rust=aarch64-apple-ios-sim; swift=arm64-apple-ios18.0-simulator
        extra=(-D KHOR_TASK_TEST -D KHOR_TASK_HANDOFF_TEST apps/mobile/ios/Tests/TaskTests.swift apps/mobile/ios/Tests/TaskRefHandoffTests.swift) ;;
  file-ttl-test|file-ttl-fixture) sdk=iphonesimulator; rust=aarch64-apple-ios-sim; swift=arm64-apple-ios18.0-simulator
        extra=(-D KHOR_TASK_TEST -D KHOR_FILE_TTL_TEST apps/mobile/ios/Tests/FileTtlTests.swift) ;;
  *) echo "Usage: $0 [test|remote-test|remote-device-qa-test|enroll-test|enroll-relay-fixture|approval-test|creator-test|creator-fixture|artifact-refusal-test|artifact-refusal-fixture|detached-test|detached-blocked-test|detached-fixture|task-test|task-fixture|task-handoff-fixture|file-ttl-test|file-ttl-fixture|simulator|device|device-qa]" >&2; exit 2 ;;
esac
root="${CARGO_TARGET_DIR:-$PWD/target}"
app="$root/khor-ios/$sdk/KhorTerminal.app"
if [[ "${1:-test}" == device-qa ]]; then
  app="$root/khor-ios/device-qa/KhorTerminal.app"
elif [[ "${1:-test}" == remote-device-qa-test ]]; then
  app="$root/khor-ios/remote-device-qa-test/KhorTerminal.app"
elif [[ "${1:-test}" == simulator ]]; then
  app="$root/khor-ios/manual-simulator/KhorTerminal.app"
elif [[ "${1:-test}" == enroll-relay-fixture ]]; then
  app="$root/khor-ios/enroll-relay-fixture/KhorTerminal.app"
elif [[ "${1:-test}" == creator-test || "${1:-test}" == creator-fixture ]]; then
  app="$root/khor-ios/creator-fixture/KhorTerminal.app"
elif [[ "${1:-test}" == artifact-refusal-test || "${1:-test}" == artifact-refusal-fixture ]]; then
  app="$root/khor-ios/artifact-refusal-fixture/KhorTerminal.app"
elif [[ "${1:-test}" == detached-fixture ]]; then
  app="$root/khor-ios/detached-fixture/KhorTerminal.app"
elif [[ "${1:-test}" == task-fixture ]]; then
  app="$root/khor-ios/task-fixture/KhorTerminal.app"
elif [[ "${1:-test}" == task-handoff-fixture ]]; then
  app="$root/khor-ios/task-handoff-fixture/KhorTerminal.app"
elif [[ "${1:-test}" == file-ttl-test || "${1:-test}" == file-ttl-fixture ]]; then
  app="$root/khor-ios/file-ttl-fixture/KhorTerminal.app"
fi
mkdir -p "$app"
export IPHONEOS_DEPLOYMENT_TARGET=18.0
features=native
if [[ "${1:-test}" == device-qa || "${1:-test}" == remote-device-qa-test ]]; then features=native,device-qa; fi
cargo build --locked --target "$rust" -p khor-mobile-transport --features "$features"
header=apps/mobile/ios/Bridge.h
sdkroot="$(xcrun --sdk "$sdk" --show-sdk-path)"
xcrun --sdk "$sdk" clang -x c -fsyntax-only -isysroot "$sdkroot" -target "$swift" -include "$header" - <<'C'
#include <stddef.h>
_Static_assert(offsetof(KhorTransportRequest, bytes) == 4, "request payload");
_Static_assert(offsetof(KhorTransportPage, bytes) == 8, "page payload");
_Static_assert(KHOR_TRANSPORT_VERSION == 1, "transport ABI version");
_Static_assert(sizeof(KhorTransportRequest) == 8196, "request layout");
_Static_assert(sizeof(KhorTransportReply) == 40, "reply layout");
_Static_assert(sizeof(KhorTransportPage) == 4104, "page layout");
_Static_assert(KHOR_MOBILE_ABI_VERSION == 2, "mobile ABI version");
_Static_assert(sizeof(KhorMobileFrame) == 32, "mobile frame layout");
_Static_assert(sizeof(KhorMobilePage) == 1032, "mobile page layout");
C
xcrun --sdk "$sdk" swiftc -parse-as-library -swift-version 6 -warnings-as-errors \
  -sdk "$sdkroot" -target "$swift" -import-objc-header "$header" \
  apps/mobile/ios/Sources/*.swift apps/mobile/ios/Host.swift ${extra[@]+"${extra[@]}"} \
  -framework Security -framework SystemConfiguration -framework Network -lc++ -lresolv \
  "$root/$rust/debug/libkhor_mobile_transport.a" -o "$app/KhorTerminal"
cp apps/mobile/ios/Info.plist "$app/Info.plist"
plutil -lint "$app/Info.plist"
if [[ "$sdk" == iphoneos ]]; then
  echo "Unsigned device build: $app"
  exit 0
fi
codesign --force --sign - "$app"
if [[ "${1:-test}" == simulator ]]; then
  cargo build --locked -p khor-cli --features khor-cli/tasks --bin khor-peer --bin khor-route --bin khor-task
  echo "Simulator application without test commands: $app"
  exit 0
elif [[ "${1:-test}" == enroll-relay-fixture ]]; then
  echo "Disposable simulator enrollment fixture (test commands included): $app"
  exit 0
elif [[ "${1:-test}" == creator-fixture ]]; then
  echo "Disposable original creator fixture (synthetic test commands included): $app"
  exit 0
elif [[ "${1:-test}" == artifact-refusal-fixture ]]; then
  echo "Disposable original artifact refusal fixture: $app"
  exit 0
elif [[ "${1:-test}" == detached-fixture ]]; then
  echo "Disposable simulator detached Task fixture (test commands included): $app"
  exit 0
elif [[ "${1:-test}" == task-fixture ]]; then
  cargo build --locked -p khor-cli --features khor-cli/tasks --bin khor-peer --bin khor-route
  echo "Disposable simulator Task fixture (test commands included): $app"
  exit 0
elif [[ "${1:-test}" == task-handoff-fixture ]]; then
  echo "Disposable iOS-origin TaskRef fixture (test commands included): $app"
  exit 0
elif [[ "${1:-test}" == file-ttl-fixture ]]; then
  echo "Disposable natural file TTL fixture (test commands included): $app"
  exit 0
fi
sim="$(xcrun simctl create "Khor-P45-$$" "${KHOR_SIM_DEVICE:-iPhone 17e}")"
trap 'xcrun simctl shutdown "$sim" >/dev/null 2>&1 || true; xcrun simctl delete "$sim"' EXIT
xcrun simctl bootstatus "$sim" -b
xcrun simctl install "$sim" "$app"
if [[ "${1:-test}" == approval-test ]]; then
  cargo build --locked -p khor-cli --features khor-cli/tasks --bin khor-task --bin khor-route
  python3 apps/mobile/ios/Tests/approval_smoke.py "$sim" "$root/debug" "$root/khor-ios/evidence"
elif [[ "${1:-test}" == enroll-test ]]; then
  cargo build --locked -p khor-cli -p khor-node -p khor-session-host --features khor-cli/tasks
  python3 apps/mobile/ios/Tests/enroll_smoke.py "$sim" "$root/debug" "$root/khor-ios/evidence"
elif [[ "${1:-test}" == creator-test ]]; then
  cargo build --locked -p khor-cli -p khor-node -p khor-session-host --features khor-cli/task-fixture
  python3 -BS apps/mobile/ios/Tests/creator_smoke.py "$sim" "$root/debug" "$root/khor-ios/evidence"
elif [[ "${1:-test}" == artifact-refusal-test ]]; then
  # Explicit frozen counterparts avoid rebuilding unrelated host binaries.
  if [[ -n "${KHOR_ARTIFACT_TEST_BINS:-}" ]]; then
    binaries="$KHOR_ARTIFACT_TEST_BINS"
  else
    cargo build --locked -p khor-cli -p khor-node -p khor-session-host --features khor-cli/tasks
    binaries="$root/debug"
  fi
  python3 -BS apps/mobile/ios/Tests/artifact_refusal_smoke.py "$sim" "$binaries" "$root/khor-ios/evidence"
elif [[ "${1:-test}" == detached-test || "${1:-test}" == detached-blocked-test ]]; then
  cargo build --locked -p khor-cli -p khor-node -p khor-session-host --features khor-cli/tasks
  python3 apps/mobile/ios/Tests/detached_smoke.py "$sim" "$root/debug" "$root/khor-ios/evidence" "$1"
elif [[ "${1:-test}" == file-ttl-test ]]; then
  cargo build --locked -p khor-cli -p khor-node -p khor-session-host --features khor-cli/tasks
  evidence="$(mktemp -d "$root/khor-ios/file-ttl-evidence.XXXXXXXX")"
  python3 -BS tests/mobile/file_ttl.py simulator --sim "$sim" --bin "$root/debug" --root "$evidence/run"
elif [[ "${1:-test}" == task-test ]]; then
  cargo build --locked -p khor-cli -p khor-node -p khor-session-host --features khor-cli/tasks
  python3 apps/mobile/ios/Tests/task_smoke.py "$sim" "$root/debug" "$root/khor-ios/evidence"
elif [[ "${1:-test}" == remote-test || "${1:-test}" == remote-device-qa-test ]]; then
  cargo build --locked -p khor-cli -p khor-node -p khor-session-host --features khor-cli/p2p
  if [[ "${1:-test}" == remote-device-qa-test ]]; then
    python3 apps/mobile/ios/Tests/remote_smoke.py "$sim" "$root/debug" "$root/khor-ios/evidence" --device-qa
  else
    python3 apps/mobile/ios/Tests/remote_smoke.py "$sim" "$root/debug" "$root/khor-ios/evidence"
  fi
else
  python3 apps/mobile/ios/Tests/pty_smoke.py "$sim" "$root/khor-ios/evidence"
fi
