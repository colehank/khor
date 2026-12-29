#!/usr/bin/env bash
# Pure fixture. Run only on an authorized build host; no SDK, APK, ADB or network.
set -euo pipefail
android=$(cd "$(dirname "$0")/.." && pwd)
output=${1:?provide an isolated test output directory}
mkdir -p "$output"
javac -encoding UTF-8 --release 8 -d "$output" \
    "$android/app/dev/khor/rebuild/terminal/ConnectionChoice.java" \
    "$android/ci/fixtures/ConnectionChoiceTest.java"
java -cp "$output" dev.khor.rebuild.terminal.ConnectionChoiceTest
