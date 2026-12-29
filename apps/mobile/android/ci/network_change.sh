#!/usr/bin/env bash
# Authorized build-host pure callback controls. No APK, ADB, SDK or network.
set -euo pipefail
android=$(cd "$(dirname "$0")/.." && pwd)
output=${1:?provide an isolated test output directory}
mkdir -p "$output"
javac -encoding UTF-8 --release 8 -d "$output" \
    "$android/app/dev/khor/rebuild/terminal/NetworkChangeGate.java" \
    "$android/ci/fixtures/NetworkChangeGateTest.java"
java -cp "$output" dev.khor.rebuild.terminal.NetworkChangeGateTest
