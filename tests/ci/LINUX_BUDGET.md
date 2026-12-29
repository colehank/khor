# Linux quality critical-path split

Baseline: `7429496f35ec7bc1fac6a26daf8291e3f409a220` (#166).
The independent source-only branch is `ci/rebuild-linux-budget`.

The two supplied hosted-runner step inventories total2155s and2682s respectively;
the latter had not completed its remaining compatibility/release/policy tail and
was killed by the existing45-minute outer limit. Compile-heavy steps consistently
slowed down, rather than a single business assertion consuming a new deadline.
For example the Runtime workspace build took221/316s while its Python cases took
56s in each run; browser compilation took244/324s. This supports separating work,
not changing test deadlines or claiming a product performance regression.

One new hosted `ubuntu-24.04` job, `linux_contracts` (25-minute outer bound), runs
the original material/layout, formatting, architecture, all-feature clippy,
workflow controls, both frozen-library compatibility/rollback checks and complete
dependency/vendor policy. It reuses the existing pinned checkout and Zig actions;
there is no new action provider, artifact transfer, cache permission or matrix.
Old sources keep their exact refs and their separate targets. Locked commands,
archive digest verification and offline vendor-advisory reuse are unchanged.

The existing `rust` job keeps its45-minute outer bound and its single warm target
for workspace tests, P6's nested Cargo checks, browser tests, real Runtime,
network/terminal/routing/Relay/task/delegation cases, release admission and offline
release CLI behavior/size/RSS/latency checks. Their commands and relative order are
unchanged, including ordinary/task-fixture feature transitions and Relay variants.
No symbols, optimization, assertions, overflow settings, compilation concurrency,
product features, business deadline or acceptance threshold changed.

The final gate now requires `linux_contracts` as well as every previous job. The
existing docs-only classification skips both Linux jobs and requires the expected
skipped results. Trust routing, self-hosted boundaries, global contents-read-only
permissions, fixed macOS source verification and all other jobs stay unchanged.

`linux_budget_inventory.json` freezes the baseline run-command hashes, destination
jobs and relative order. `rebuild_route.py` checks every command occurs in its
expected place (toolchain verification intentionally occurs in both jobs), fixed
old refs, action pins, checkout credential settings, unchanged other jobs and the
unchanged permission boundary. It executes the actual inline classifier with a
local fake Git output for document-only/source/workflow/lookalike paths, and the
actual gate for success/failure/cancel/skip outcomes including the new job.

```sh
python3 -B tests/ci/rebuild_route.py
python3 -B -m unittest discover -s tests/release -p 'test_*.py'
```

The source checks build no binaries and contact no service. Independent CI must
still establish the net critical-path gain and hosted runner-minute cost. Moving
clippy can duplicate some proc-macro/build-script and Zig work formerly available
to workspace tests; no fixed speedup is asserted from summing moved step times.
Compare both job durations, total runner minutes, the workspace compile phase and
all final gate results on the next run before considering any further changes.
