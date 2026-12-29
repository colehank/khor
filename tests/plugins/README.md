# P6 plugin acceptance

This harness covers the smallest Khor extension contract on a clean local
catalog. It is intentionally deterministic and does not claim a real device,
remote node, package market, signature verifier, or operating-system sandbox.
The opt-in Linux check below provides separate, narrower evidence.

Run it from the workspace root with

```sh
python3 tests/plugins/verify.py
```

The harness runs the authoritative suites for the current P6 slice.

- `khor-markdown-export` proves deterministic fenced Markdown output, Unicode
  preservation, and manifest compatibility.
- `khor-runtime::helper_boundary` proves metadata-only installation, clean
  helper execution context, permission denial before spawn, timeout/output/RSS
  budgets, package-version matching, running-helper revocation, and uninstall
  cleanup.
- `khor-runtime::package_directory` proves an independent package directory
  can copy and run a helper, rejects symlinks and extra files, and retains the
  old version after a failed upgrade.
- `khor-cli::package` proves an author can install, inspect, revoke, upgrade,
  and uninstall a local package or package directory through JSON CLI records.

The JSON summary includes `real_device_verified: false` and
`os_sandbox_verified: false` deliberately. Declared permissions are checked by
the Host policy, but they are not an operating-system sandbox. The helper
protocol is a bounded local subprocess boundary and does not load dynamic
libraries or open a network connection.

## Linux isolation check

Use a non-root Linux x86_64 glibc builder with Bubblewrap, prlimit and
unprivileged user namespaces enabled. Use a private, executable scratch
directory on that builder. Keep scratch and targets in the user home. These checks do not need or change machine policy.

```sh
set -eu
mkdir -p "$HOME/khor-netlab"
export TMPDIR="$(mktemp -d "$HOME/khor-netlab/plugin-test.XXXXXXXX")"
test -n "$TMPDIR"
target="${CARGO_TARGET_DIR:-target}"
cargo test --locked -p khor-runtime --features linux-sandbox --lib sandbox
cargo test --locked -p khor-runtime --features linux-sandbox --test helper_boundary linux:: -- --ignored
cargo build --locked -p khor-runtime --bin khor-plugin-helper-fixture
cargo build --release --locked -p khor-cli --bin khor-cli
bash tools/architecture/check-cli-budget.sh "$target/release/khor-cli"
cp "$target/release/khor-cli" "$TMPDIR/default"
cargo build --release --locked -p khor-cli --bin khor-cli --features linux-sandbox
python3 tests/plugins/linux_sandbox.py "$TMPDIR/default" "$target/release/khor-cli" "$target/debug/khor-plugin-helper-fixture"
```

Both live tests assert that the backend is available. Run them explicitly
because ordinary hosted runners may disable user namespaces. A trusted
control checks the fixture can read a temporary secret, write its temporary
working directory, spawn a child and reach a local listener. Applying the
profile to the same fixture must deny all four and reject a large memory
reservation. Timeout and revocation checks observe the workload inode in
the test process tree and verify it stopped. The CLI comparison also
requires a real JSON result from the isolated invocation and an explicit
refusal from a build without the backend. It reports the two binary sizes
separately. These results apply only to the tested local profile.

### Local evidence · 2026-12-29

Linux 5.15 x86_64, Bubblewrap 0.4.0, util-linux 2.34, unprivileged account.
Both profile unit tests and both live tests passed. The CLI comparison
returned `default_required=denied`, `isolated_json=passed` and
`revoked=denied`. The default release measured 1,046,360 bytes and 2,500 KiB
peak RSS under the existing 1 MiB and 8 MiB CLI gates. The experimental
feature build measured 1,061,112 bytes, above that binary budget. It stays
opt-in. No remote Trust delegation, other OS or arbitrary native plugin
safety has been certified.
