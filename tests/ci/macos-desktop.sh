#!/usr/bin/env bash
set -euo pipefail
: "${RUNNER_TEMP:?}"
target="${CARGO_TARGET_DIR:-target}"

# Apple Ghostty uses the locked XCFramework and verifies its SHA256; no Zig.
# GHOSTTY_RELEASE_DIR may name the directory containing the matching offline zip.
# Source/library/prebuilt-URL overrides are separate explicit operator choices.

# Load pinned toolchain
rustup show active-toolchain

# Lint actual macOS GPUI code
cargo clippy --locked -p khor-desktop --all-targets --all-features -- -D warnings

# Test retained sessions, native input, real tasks and QA protection
cargo test --locked -p khor-desktop --all-features

# Compile the on-demand native browser and its WebKit fixture
mkdir -m 700 "$RUNNER_TEMP/browser-helper" "$RUNNER_TEMP/browser-view" "$RUNNER_TEMP/browser-data"
python3 tests/browser/build_probe.py --root "$RUNNER_TEMP/browser-helper" --entry host
python3 tests/browser/build_probe.py --root "$RUNNER_TEMP/browser-view" --entry view
python3 tests/browser/build_probe.py --root "$RUNNER_TEMP/browser-data" --entry data

# Build ordinary desktop without QA writers
cargo build --locked -p khor-desktop
cargo test --locked -p khor-desktop
# Reuse the warm dependencies; exercise only the explicit fallback factory.
# --lib does not replace the ordinary desktop binary checked below.
cargo test --locked -p khor-desktop --features alacritty-compat --lib terminal_grid::selection_tests
qa_exit_code=0
"$target/debug/khor-desktop" --node-data "$RUNNER_TEMP/absent-node" --acceptance-report "$RUNNER_TEMP/forbidden-report" || qa_exit_code=$?
test "$qa_exit_code" -eq 2
test ! -e "$RUNNER_TEMP/forbidden-report"
test ! -e "$RUNNER_TEMP/absent-node"
qa_exit_code=0
"$target/debug/khor-desktop" --node-data "$RUNNER_TEMP/absent-node" --acceptance-commands "$RUNNER_TEMP/forbidden-command" || qa_exit_code=$?
test "$qa_exit_code" -eq 2
test ! -e "$RUNNER_TEMP/forbidden-command"
python3 -m py_compile tests/desktop/sessions.py tests/desktop/grids.py tests/desktop/grid_performance.py tests/desktop/raw.py tests/desktop/native.py tests/desktop/records.py tests/desktop/creation.py tests/browser/desktop.py tests/browser/data_isolation.py tests/browser/desktop_peer.py tests/browser/remote_view.py
