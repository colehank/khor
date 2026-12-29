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

## Markdown export

`python3 tests/plugins/verify.py` includes the Unix trusted-local integration.
Run the standalone and optional Linux profile independently with

```sh
python3 tests/plugins/markdown.py
python3 tests/plugins/markdown.py --linux-sandbox
```

These commands build a separate package executable and exercise the Host
with actual installed copies. The Linux variant requires the profile above.
Both verify denial after upgrade, uninstall, identical reinstall and revoke,
then explicitly reinstall to save the exact selected Unicode document.
A synthetic owner source separately verifies grant changes and unconfirmed
reads, including loss of permission between staging and publication.
A controlled helper records its actual JSON request and proves lazy startup,
read-only denial, cancellation while running and rejection of injected
content. These fixtures do not demonstrate real remote Trust delegation.

To stage a reviewed local package without rebuilding Khor itself, use a
private scratch directory. Substitute the location of an existing CLI.

```sh
cargo build --locked -p khor-markdown-export --bin khor-markdown-export
target="${CARGO_TARGET_DIR:-target}"
python3 plugins/markdown-export/package.py "$target/debug/khor-markdown-export" ./export-v1
khor-cli --root ./catalog package install ./export-v1
python3 plugins/markdown-export/package.py "$target/debug/khor-markdown-export" ./export-v2 --version 0.2.0
khor-cli --root ./catalog package upgrade ./export-v2
khor-cli --root ./catalog package uninstall markdown.export
```

The example intentionally reuses one binary across two package versions to
exercise catalog rotation. Trust decisions must use an independent digest
of the reviewed build, never a digest self-attested by a downloaded plugin.

### Local evidence · Markdown package · 2026-12-29

Turing, Rust 1.100.1 x86_64 Linux. The trusted-local run passed all seven
tests, including refusal to launch without a requested backend. The explicit
Bubblewrap run passed six tests, including the installed Rust executable
under the required profile. The synthetic-control scripts deliberately
execute only in trusted-local mode. The unmodified CLI also installed and
invoked the new package. Before and after rebuilding the default CLI, the
release measured 1,046,360 bytes. The latter recorded 2,496 KiB peak RSS,
and its normal/build dependency tree excluded the Markdown executable.

## Optional desktop action

Run `python3 tests/plugins/desktop.py` to create a private Node and Session
Host, capture a real Shell marker through the desktop session adapter, and
save a selected line with the installed helper. The test cancels an action,
takes and releases the actual terminal controller, checks stale approval
and revocation, then proves the original PTY still accepts input. It never
opens a GUI and does not exercise the OS save picker.

### Shell under helper faults

Run `python3 tests/plugins/desktop.py --pressure` for the same test plus six
trusted-local, single-process fixtures installed into a second private
catalog. They cover active package revocation, timeout, nonzero exit, signal
termination, a change of terminal controller and closure of the export view.
The last two release a valid delayed document after the original permission
has expired. Both must return an explicit authorization denial. The Host suite
also demotes a previously authorized source to read-only while exporting
and checks that another attempt cannot read the selection again.

Before invoking each fixture the test checks that the startup marker is
absent. It checks the complete JSON wire for only the selected text, monitors
the recorded PID and requires the runner to reap it before returning. It
uninstalls every fixture and checks the package directory is gone. While a
helper is blocked, the desktop adapter writes a unique command to the same
Shell, requires both a delivered receipt and a Shell-generated ACK within
two seconds, and confirms the helper is still alive. Only the original
receipt may be polled. It checks input again after each failure. The
measurement includes local IPC and storage. It excludes UI painting. It
does not cover arbitrary trusted descendants, killing the app itself, or a
remote guest device.

On Turing on 2026-12-29, the Linux desktop model on `489b3facd` with this
Markdown feature passed all six cases. A debug run measured 380 ms before
the faults and 252, 526, 413 and 227 ms during the four blocked requests.
The recorded PID was gone 241 ms after starting revocation and 5.19 s after
starting a deliberately hung call. These are individual samples on the home
filesystem, not an interactive latency target. The raw pressure log has
SHA-256 `5a8587a9f94151a68d6f51c5fd679be0f3a18ba9100188ecd46b60cd00339fbb`.
The updated Host suite passed seven trusted-local and six optional-profile
tests. Its log has SHA-256 `7bdc7cfbda16e81209c459aa8e4a48bb77f37f59a15b8a4e016b958a41112b44`.

### Manual desktop check

For the native UI, use macOS with a disposable local Shell and a reviewed
local build. There is no macOS OS sandbox in this feature. Build a trusted
local example, obtain its hash independently of the package and install
into a fresh private catalog.

```sh
cargo build --locked -p khor-cli --bin khor-cli
cargo build --locked -p khor-markdown-export --bin khor-markdown-export
cargo build --locked -p khor-desktop --features markdown-export
bin="${CARGO_TARGET_DIR:-target}/debug"
lab="$(mktemp -d "${TMPDIR:?set TMPDIR to private scratch}/khor-markdown.XXXXXXXX")"
mkdir -m 700 "$lab/catalog"
digest="$(shasum -a 256 "$bin/khor-markdown-export" | cut -d ' ' -f 1)"
python3 plugins/markdown-export/package.py "$bin/khor-markdown-export" "$lab/package"
"$bin/khor-cli" --root "$lab/catalog" package install "$lab/package"
"$bin/khor-desktop" --node-data "$PRIVATE_TEST_NODE" --markdown-catalog "$lab/catalog" --trust-markdown-sha256 "$digest"
```

Both options are required to enable the action. A build without the feature
rejects them. Open a live local Shell in text mode and choose 导出 Markdown.
Pick a single line or the two ends of a contiguous range, review the selected
line numbers, then choose 预览所选内容. A second explicit action, 另存为,
opens the system picker. Choose a new .md file. Cancelling or changing the
active view invalidates the pending selection. Check the old document cannot
be saved after controller turnover, package revoke or uninstall.

The source checks private catalog ownership and queries the original
authenticated Session Host for current terminal status. It fails closed when
the terminal is held, busy or reserved by a gateway. No control lease is
claimed. The grant binds the owner UID, pinned source directory, session,
generation, controller epoch and one local action. This is local owner
approval, not a remote export grant or a server-side document signing API.

### Native GPUI acceptance on macOS

The explicit QA build adds status-only commands for open, row selection,
preview and cancel. The probe cannot inject document text, retrieve the
preview contents or pass a save path. The existing owned-window suite first
runs its normal assertions. With the extra switch it opens three additional
windows on an isolated PTY. It attempts direct invocation without an opt-in,
checks a wrong digest, refuses empty selection, captures the real preview
and rejects a revoke between selection and helper invocation.

```sh
python3 tests/plugins/desktop.py --macos-gpui "${PRIVATE_LAB:?set PRIVATE_LAB}/new-run"
```

This command runs the PTY test, builds the CLI, builds the desktop with
`qa,markdown-export`, then runs `tests/desktop/sessions.py --markdown`.
An integration test can overwrite the desktop executable in a shared target
directory. Keep this order or use separate targets. The macOS PTY test also
enables QA to keep the expected executable features.

The new directory must be absent. `markdown-preview.png` is a capture of
the synthetic test window. The native picker still needs a manual check.
