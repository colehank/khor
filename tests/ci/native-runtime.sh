#!/usr/bin/env bash
set -euo pipefail
: "${RUNNER_TEMP:?}"
target="${CARGO_TARGET_DIR:-target}"

# Load pinned toolchain
rustup show active-toolchain

# Build and test scoped native execution profiles
cargo clippy --locked -p khor-node -p khor-session-host --all-targets --all-features -- -D warnings
cargo test --locked -p khor-protocol -p khor-node -p khor-session-host
cargo build --locked -p khor-node -p khor-session-host
mkdir -m 700 "$RUNNER_TEMP/native-runtime-lab"
python3 tests/runtime/native.py "$target/debug/khor-node" "$target/debug/khor-session-host" "$RUNNER_TEMP/native-runtime-lab/check"
python3 tests/runtime/cli_observation.py "$target/debug/khor-node" "$target/debug/khor-session-host" - "$RUNNER_TEMP/native-runtime-lab/cli-read"

# Preserve the ordinary PTY host without native dependencies
cargo build --locked --no-default-features -p khor-session-host --target-dir "$RUNNER_TEMP/native-plain-target"
python3 tests/runtime/owned_process_test.py "$RUNNER_TEMP/native-runtime-lab/cleanup-controls"
python3 tests/runtime/controller.py "$target/debug/khor-node" "$RUNNER_TEMP/native-plain-target/debug/khor-session-host" "$RUNNER_TEMP/native-runtime-lab/plain"
