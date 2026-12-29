#!/usr/bin/env bash
# Isolated source/CI regression only. No APK, ADB, SDK or network involved.
set -euo pipefail
android=$(cd "$(dirname "$0")/.." && pwd)
output=${1:?provide an isolated test output directory}
shift
mkdir -p "$output"
javac -encoding UTF-8 --release 8 -d "$output" \
    "$android/src/dev/khor/rebuild/terminal/InputFlow.java" \
    "$android/ci/fixtures/InputFlowTest.java"
java -cp "$output" dev.khor.rebuild.terminal.InputFlowTest "$@"
