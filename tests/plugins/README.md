# P6 plugin acceptance

This harness covers the smallest Khor extension contract on a clean local
catalog. It is intentionally deterministic and does not claim a real device,
remote node, package market, signature verifier, or operating-system sandbox.
Those boundaries remain separate product work.

Run it from the workspace root with

```sh
python3 tests/plugins/verify.py
```

The harness runs the three authoritative suites for the current P6 slice.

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
