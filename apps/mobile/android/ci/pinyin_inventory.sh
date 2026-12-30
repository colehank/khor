#!/usr/bin/env bash
# Independent optional hosted entry; retain every original gate and deadline.
set -euo pipefail
source apps/mobile/android/ci/emulator.sh
# The sourced owner keeps its fresh AVD alive until this shell's EXIT cleanup.
# No existing workflow or its budget/command is changed by adding this entry.
python3 -BS "$android/ci/pinyin_inventory_test.py"
timeout 2m python3 -BS "$android/ci/pinyin_inventory.py" \
    --serial "$ANDROID_SERIAL" --apk "$target/probe.apk"
