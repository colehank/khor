#!/usr/bin/env bash
# Remote/source QA only. Never included in an APK.
set -euo pipefail
android=$(cd "$(dirname "$0")/.." && pwd)
output=${1:?provide an isolated test output directory}
mkdir -p "$output"
javac --release 8 -d "$output" \
    "$android/app/dev/khor/rebuild/terminal/ClipboardOwnership.java" \
    "$android/ci/fixtures/ClipboardOwnershipTest.java"
java -cp "$output" dev.khor.rebuild.terminal.ClipboardOwnershipTest
