# Browser owned process cost (opt-in macOS QA)

This extends the existing `owned_evidence.py` identity check and the public
`proc_pid_rusage` API already used by `tests/desktop/owned-memory.c`. It does not
modify the product or assume which browser toolkit is present. Supply only PIDs
and exclusive absolute argv markers recorded by the isolated launch harness:
desktop, its explicitly launched native browser helper, and its test Host.
Do not discover more PIDs with a global process list or service-name match.

On the authorized QA Mac (not the source-only machine), compile once:

```
xcrun clang -Wall -Wextra -Werror -O2 tests/browser/owned_cost.c -o RUN/owned-cost
```

Use an existing private exclusive RUN directory and `umask 077`. Reuse the same
explicit PID arguments at each phase; placeholders below are not shell variables:

```
python3 -B tests/browser/owned_cost.py --sampler RUN/owned-cost \
  --owned DESKTOP_PID:/absolute/RUN/gui.json \
  --owned HOST_PID:/absolute/RUN/data \
  --owned HELPER_PID:/absolute/RUN/cache --output RUN/opened-start.json
```

After a controlled interval, run the same command with
`--previous RUN/opened-start.json --output RUN/opened-end.json`.
Measure idle, loaded, stalled, recovered and after browser close separately.
Do not claim interval CPU from a single point. No sleep, GUI action, retry,
screenshot or shutdown is performed by this helper. The operator uses the
existing isolated harness to trigger each phase and close its owned processes.
For a stable interval use at least one second and record the chosen duration.

After closing the entire explicitly supplied subset, run the same PID arguments
with `--closed --previous RUN/opened-end.json --output RUN/closed.json` (sampler
is not needed). It calls only `kill(pid, 0)` and sends no signal. Absent PIDs prove
that subset disappeared; permission denial, still-alive PID or reused PID is
unconfirmed. No memory counter is fabricated as zero. This does not prove global
RAM has fallen by the previous footprint sum. If only the helper closes while
Host/desktop remain, create a separate helper-only baseline pair and verify that
subset; the full PID set check must remain unconfirmed until all close.

## Meaning and limits

- `physical_bytes` is the kernel physical-footprint ledger, not RSS. Apple
  describes footprint as including dirty, compressed and swapped accounting;
  it is not simply currently resident physical RAM. Resident size stays separate.
- CPU counters are retained as Mach ticks; the sampler includes public
  `mach_timebase_info`. Python converts the **delta** using integer arithmetic.
  `cpu_percent_one_core` is interval CPU, and can exceed 100 on multiple threads.
  The 125/3 Apple Silicon timebase is covered by a negative control.
- `start_abstime` detects PID replacement between samples. Before/after each
  sampler call, reuse the old explicit-PID argv marker check; output never exports
  argv, marker, text or credentials. Kernel sampling and argv checks are separate
  calls, not an atomic identity lease; discard any mismatch. Do not reuse a run
  marker for unrelated processes. No replacement PID is followed automatically.
- Samples of separate PIDs are sequential, not a simultaneous group snapshot.
  `footprint_sum_bytes` is only the sum of supplied per-process ledgers, not
  deduplicated application RAM or a proven lower/upper bound for the whole group.
- **Every result has `complete:false`.** WebKit network/content/GPU XPC services
  may be shared or launchd-owned. This tool has no supported reliable ownership
  proof for them and never enumerates or samples them. A service name, PPID,
  temporal correlation, window, or bundle label alone is not accepted ownership.
  XPC attribution/reclamation and complete application-group cost remain gaps.
- Exit 0 means only that the requested owned-subset operation was verified.
  `subset_valid:false`, null aggregate, nonzero exit preserve missing/denied/
  changed identity evidence. Never call exit 0 a complete application-group pass.

The sampler uses no task port, private API, entitlement or elevated privilege.
If public APIs deny access, retain the failure; do not rerun with sudo.

Reference: [Apple footprint API discussion](https://developer.apple.com/videos/play/wwdc2022/10106/)
and [Apple rusage structures](https://github.com/apple/darwin-xnu/blob/main/bsd/sys/resource.h).
The installed SDK headers and actual QA result are authoritative for the target
Mac. No C compilation or macOS process sampling was performed in source-only
validation.

## Lightweight negative controls

```
python3 -B -m unittest discover -s tests/browser -p 'test_owned*.py'
```

Tests mock all process access and check wrong marker blocks the sampler, explicit
PID-only selection, PID reuse, missing counters, counter regression, non-1:1
clock conversion, duplicate invalid specification and closed/permission outcomes.
Keep both original baseline and end JSON for independent delta recomputation.

Schema 2 baselines are strictly sampled (`mode:sample`), confirmed, nonempty,
and contain unique matching PIDs with all raw counters. Any supplied previous
file is validated, including falsey JSON such as `{}` or `null`; closed outputs
and legacy schema 1 cannot serve as baselines. Recreate baseline samples with the
new helper. Each PID row binds its exclusive argv marker using domain-separated
SHA-256; the plaintext marker is not exported. The digest checks same-run context,
not authenticity of an editable local report. Changing the marker requires a
fresh baseline. Both CPU components must independently increase or stay equal;
a falling user counter cannot be hidden by a rising system counter or vice versa.
