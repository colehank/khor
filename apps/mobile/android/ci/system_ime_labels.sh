#!/usr/bin/env bash
# Pure Java selector controls; no Android SDK, APK, ADB or network.
set -euo pipefail
android=$(cd "$(dirname "$0")/.." && pwd)
output=${1:?provide an isolated test output directory}
mkdir -p "$output"
javac -encoding UTF-8 --release 8 -d "$output" \
    "$android/test/dev/khor/rebuild/terminal/SystemImeLabels.java" \
    "$android/test/dev/khor/rebuild/terminal/GboardLayout.java" \
    "$android/ci/fixtures/SystemImeLabelsTest.java" \
    "$android/ci/fixtures/GboardLayoutTest.java"
java -cp "$output" dev.khor.rebuild.terminal.SystemImeLabelsTest
java -cp "$output" dev.khor.rebuild.terminal.GboardLayoutTest
