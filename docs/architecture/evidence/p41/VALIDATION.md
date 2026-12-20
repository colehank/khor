# P4.1 validation

2026-12-20. Source includes rebuild #74 (`8711c4b70`). Development Rust 1.100.1;
core minimum Rust 1.95.0. All builds ran in task-owned remote caches, with separate
HOME/CARGO_HOME/target/TMPDIR. The local checkout remained source-only.

- Apple Silicon: desktop all-target/all-feature Clippy with warnings denied;
  5 unit tests; ordinary build rejects QA flags with exactly exit 2 and creates
  neither Node data nor report. Native GPUI runtime shaders and actual system
  font glyphs were verified, without the standalone Metal compiler.
- `tests/desktop/macos.py`: six groups passed for owned light/dark windows,
  real Node Ping and Workbench text task, corrupt metadata and Node stop/restart
  preserving the active page, long Chinese filename/narrow window, and 30 real
  file tasks. A scroll event dispatched only to the owned GPUI Window reached
  list item 30 while the active task/result stayed intact. PNGs came from that
  window's own scene; no user application or desktop was captured. Completion
  now follows atomic no-clobber publication and a full PNG decode after cleanup;
  three successive native runs passed. The same-path writer and 33-byte truncated
  PNG negative cases reject safely.
- Linux: full workspace/all-target/all-feature Clippy, workspace tests and
  architecture tests passed. Rust 1.95.0 workspace tests with only desktop
  excluded also passed, including architecture metadata resolution of the
  new dependency graph.
- cargo-deny 0.20.2: advisories, bans, licenses and sources passed with the
  exact documented exceptions. Policy checks rejected 14 mutated real-graph
  cases, including another ttf-parser version and newly reachable Core,
  Headless and SessionHost paths.
- Original release CLI budget: 536816/1048576 bytes, peak RSS 2236/8192 KiB,
  warm median 0/200 ms. No threshold changed.

Reproduce with the commands in `docs/architecture/desktop.md`, the repository's
original architecture/CLI checks, and `tools/architecture/check-network-policy.py`.
The workflow retains all existing Runtime, catalog, terminal, sharing, routing
and Relay checks, and adds macOS compilation/QA protection and a core MSRV job.
Required GitHub CI remains the merge gate; this record is not a CI substitute.

This is the minimal macOS entry. Tasks are current-application memory only and
are cleared on close. The P4.2 visual review must distinguish hover from selected
rows, which currently share a fill token. No editor/session renderer, durable task
engine, installer or distribution is delivered by P4.1. The narrowly documented
font-parser maintenance exception must be reviewed again before distribution.
