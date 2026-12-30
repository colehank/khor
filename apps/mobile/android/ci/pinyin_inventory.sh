#!/usr/bin/env bash
# Source only after every original gate in the owned hosted emulator entry.
set -euo pipefail
if [[ ${BASH_SOURCE[0]} == "$0" || ${KHOR_SYSTEM_IME_QA:-0} != 1 ]]; then
    echo 'Pinyin inventory requires the original opted-in emulator owner' >&2
    return 1 2>/dev/null || exit 1
fi
python3 -BS "$android/ci/pinyin_inventory_test.py"
timeout 2m python3 -BS "$android/ci/pinyin_inventory.py" \
    --serial "$ANDROID_SERIAL" --apk "$target/probe.apk"
