# P2.4 / QA.1: bounded file + terminal coexistence

This is an independent, opt-in **partial G7/G8** harness on `02f6b32d3`, not a
replacement for existing runtime/routing/recovery gates or proof of full network
inheritance. It reuses real Lab creation/receipt cleanup and the public
khor-route/khor-peer CLI operations. No product transport, CI, timeout or old
performance threshold is changed.

The historical feat/net worktree entry is absent; planning references are the
fixed `609cf5c1c` STATE/PLAN. Current requirements come from
`docs/architecture/network-inheritance.md` G7/G8 and `budgets.md`, not historical
parameters. Ordinary release performance and diagnostic builds must stay separate.

## Exact scope

One fresh provider identity, one paired client identity, one existing Unix PTY,
one route server with the actual Runtime, and one synthetic 1MiB file. Both
businesses use the same authenticated provider and server process/iroh endpoint.
The terminal client is persistent; each file chunk uses the exposed cold CLI
file request with its own endpoint/connection. This is **not** a shared QUIC
stream, persistent bulk-client throughput, WAN, Relay, SSH, multi-device fairness,
mobile power, or a vendor-patch removal comparison.

The server has different named admission pools: routing_files=4, routing_io=8,
terminal/general PeerHost.io=4. CPU, Tokio/blocking execution and filesystem
metadata may still contend. Static capacity references are not runtime queue
measurements. Server/transport queue occupancy, all connection counts, probes,
wire throughput, wakeups and bulk-child resource peaks are explicitly unknown.
The measured harness counts are active owned bulk clients, completed validated
chunks, and the one outstanding terminal CLI command/receipt-query counts.

## Fixed workload and hard correctness

The harness exclusively creates a private root. A fixed pattern gives each of
64 aligned 16KiB file chunks different content. All replies must match the
provider/resource/generation, pinned revision, offset, length and exact bytes.
No user files or installed sessions are used. The named file grant is fixed at
120000ms and is never refreshed; expiry during the workload fails the run.

Phases are fixed alone then coexist, on the same original terminal. Each phase
has 5..100 explicitly selected samples (default20). Each sample sends exactly
one input with a new increasing executor request ID, appends that ID and the
shell's actual `$$` to one effects file, and emits a matching terminal marker.
Unknown only queries the same original Receipt; no input is retried. Generation
and digest must match. The exact effects file must remain ordered, with no
missing, duplicate or foreign shell entry. A real cursor-advancing Read must
contain that sample's marker. Input + receipt + effect uses a single five-second
budget; each Read has its own existing five-second request budget. Each phase
also has a finite 120-second test guard, without extending product deadlines.

Coexistence runs 1..4 workers (default2), each at most8..2048 chunks (default256),
continuously cycling the immutable file until interactive samples finish or its
fixed cap is reached. First validated file progress precedes coexist sampling.
Every sample must observe at least one live bulk client; exhausting the fixed
load early fails instead of silently labelling later standalone samples loaded.
At least one additional chunk must complete inside the measured phase window.
Payload bytes/second count only fully validated replies completed in that window,
excluding warm-up, protocol overhead and incomplete cancelled requests. Per-worker
rates and Jain fairness are application observations, not path-level fairness.

One live owned file process receives SIGINT after the interactive window. It
must exit with that signal within five seconds; a natural-completion race fails
rather than being retried or called cancellation. Other workers drain their
current bounded read and stop. The separate drain time is reported. A remote
cancellation acknowledgment, unfinished disk-job count and freed server permits
are **unknown**, since this CLI exposes none; process exit cannot prove them.

Before explicit withdrawal, fresh file/terminal reads must still succeed. After
withdrawal, the file request and terminal Read/Input must be refused, with effects
unchanged. Session record/PIDs and the sole Runtime session must remain original.
Linux start ticks and the shell's self-reported PID independently check continuity.
Owned CLI/server/Node handles and original Host/Shell exit observations are retained.
Cleanup attempts remain independent even after an earlier cleanup failure.

## Measurement and predefined gates

result.json retains all successful sample timings plus any partial phases,
attempt count, fixed failure stage/type, worker failure facts and cleanup outcome.
It never retries a failed run. Input-reply, original-receipt confirmation and Read
latencies are separate; effect confirmation is also a hard correctness requirement.
The estimator is nearest rank: p50 requires2, p95 requires20, p99 requires100
samples. Missing tails are null, not zero or invented maxima. Twenty samples are
exploratory and cannot support a strong tail/distribution claim.

Linux `/proc` is read only for known owned role PIDs: server, Node, Host, Shell,
terminal client. PSS/FD/thread maxima are sampled after transactions, not exact
peaks; short bursts may be missed. CPU uses same-process start ticks and delta
user+system ticks, in seconds and percent of one core. Do not sum per-role peak
PSS values into an invented simultaneous total. Missing/unsupported metrics are
unknown. This observer's overhead is present in both phases but bulk continues
while sampling; its perturbation is not zero.

`--mode measure` (default) reports functional success separately and overall
passed=null. It does **not** pass a numeric performance gate. `--mode gate`
requires predeclared absolute p95, coexist/alone p95 ratio and minimum payload
throughput limits. They apply to all three latency metrics and are copied to the
manifest before execution. Optional p99 limits require100 samples. No threshold
is supplied by this patch or inferred after seeing results; existing P0 budgets
remain unrelated and unchanged. Gate mode exits nonzero on any limit failure.

## Independent reproduction

Required binaries: khor-cli package built with `p2p`, producing khor-route and
khor-peer, plus khor-node and khor-session-host. No `peer-relay`, `tasks`, GUI,
mobile or diagnostic feature is needed. Prefer the same ordinary release build
for both candidates, on an isolated Linux executor without background builds.
This script does not build, install tools, use SSH or change network policy.

```sh
python3 -B tests/coexistence/verify.py --bins /explicit/release-bins \
  --root /short/new-private-root --source-commit EXACT40HEX \
  --storage-label local-disk --samples 20 --bulk-workers 2 --bulk-chunks 256
```

For an actual frozen numerical gate, add values decided **before execution**:

```sh
--mode gate --max-p95-ms PREDECLARED_MS --max-p95-ratio PREDECLARED_RATIO \
--min-bulk-bps PREDECLARED_BPS
```

To evaluate a p99 limit, use `--samples 100 --max-p99-ms PREDECLARED_MS` and a
sufficient but still fixed bulk cap. Too short a workload, cancellation race,
expired grant, unknown receipt, timeout or insufficient samples remains failure
or unknown, not an excuse to extend a gate. Use new roots for every run and
retain all original failures. source-commit/storage-label are declarations, not
verified provenance; binary SHA-256 hashes bind the actual executable files.

This first loop is fixed-order and cold-file-CLI; balanced order, stable long-lived
bulk clients, full server queue/resource return-to-baseline telemetry, explicit
network faults, multiple physical hosts, packet/energy metrics and long soak are
still unverified. It cannot establish all of G7/G8 or remove any legacy patch.

Source-only controls:

```sh
python3 -B tests/coexistence/metrics_test.py
python3 -B tests/coexistence/verify.py --help
```

Controls cover finite quantiles, absent/replaced processes, missing PSS, frozen
limit failures, exact input framing, the synthetic `$$` effect requirement, and
the real bulk worker rejecting corrupt bytes, wrong offsets and wrong revisions
with one mocked child invocation and no silent retry. Additional controls reproduce
a zero-live-process handoff gap, retain its exact failing snapshot even when a
later process is live, and reject a configured chunk count above the finite cap.
No service binaries, real network workload or build was run on the Mac checkout.


### Frozen p99 workload and failure localization

The default remains256 chunks per worker. For a predeclared p99 run, explicitly
select `--samples 100 --bulk-workers 2 --bulk-chunks 2048` (or4 workers when that
is the fixed workload under test). The allowed maximum is2048 per worker and8192
total chunks; the manifest records both limits before execution. This is at most
128MiB of validated application payload at4 workers. No automatic replenishment,
limit selection based on observed results, retry, file grant extension or phase
budget extension occurs. The 120-second phase guard, five-second interactive
budgets, 15-second file watchdog and fixed120000ms file grant remain unchanged.
A chosen cap can still be exhausted and must still fail.

Failure records now include a fixed `check` label. For the input-before-bulk
liveness assertion, `failure_trigger` freezes the **exact** counter snapshot,
zero-based phase sample index and next synthetic request number before raising.
No next Input has been sent at that point. The later `bulk_failure_snapshot`
remains separate: workers can advance between the failing check and exception
handling. In the original driver its `active` field counted registered children;
it did not prove that those children were alive. Both snapshots now report live
processes from `poll()`, registered/exited children, live worker threads, started
and completed chunks, remaining fixed capacity, and fixed worker-state enums.
They contain no command lines, PIDs, paths, identities, file content or output.

Cold CLI workers necessarily have gaps between a completed child and the next
registered/live child; a child can also be registered but already exited while
its reply is being validated. Several workers can align in those gaps, producing
`active=0` while threads remain alive and capacity remains. The strict
`active>0` assertion is preserved at the point Input is sent. A direct zero-live
snapshot still fails that assertion; a separately bounded preparation step below
may establish real overlap first. The original negative control deliberately
creates a gap and confirms that the raw assertion stays red, with its frozen
snapshot unchanged after a later child becomes live.


### Bounded handoff preparation before the one Input

Each interactive sample now starts its existing five-second Input/Receipt/effect
budget **before** overlap preparation. A zero-live snapshot can wait at most50ms,
with1ms observation intervals and an absolute64-observation cap, only when there
are no worker errors, fixed capacity remains, a worker is alive, and the remaining
states are explicitly spawning/between (completed workers may be exhausted), or
a request/validating worker has its own registered child proven to have exited
with status0. A running/unbound request or validation state, worker error,
exhausted workload, no living worker,
or the fixed wait/original deadline immediately remains failure. This observer
issues no file request, Input or Receipt; it only reads harness counters.

The driver rechecks a live child immediately before its one Input send. A second
gap at that point remains red; it does not restart preparation or resend Input.
Input-reply and original-receipt latency start before preparation, so waiting is
included in both reported percentiles and consumes the original budget. Samples
also retain separate `overlap_wait_ms`, observation count and actual send-to-reply
latency. The existing Read has its original independent five-second budget, and
the entire phase's120-second deadline remains anchored before all samples.

Each coexist sample records actual validated chunk/byte progress between the
send-time counter snapshot and completed terminal Read. At least one valid bulk
chunk must complete in **each** such window; a living thread or preparation wait
alone cannot count as concurrent progress. The row is preserved even when this
additional check fails. Cancellation, revocation, fixed caps, one-input effects
and receipt identity checks retain their existing conditions.

Controls cover healthy handoff becoming live, immediate worker/error/exhaustion
and nonhandoff rejection, stuck50ms handoff and a shorter original deadline, and
per-sample zero-progress rejection. No business request is retried in any control.


A zero-live request/validating state is eligible only when the **same worker's**
registered child has actually exited successfully. Snapshots classify each owned
child as unregistered/live/exited_ok/exited_error, with one `poll()` observation
per child and no exported PID or command. This covers the natural interval after
process exit but before `communicate()`/reply validation advances the worker's
state. A nonzero exit fails immediately, even before the worker records its error;
an unbound validation state remains ineligible. JSON/content validation is still
mandatory, and a later failure still fails the entire run. An exited process is
never itself counted live: the driver must observe a new actual live child within
the same original50ms budget and at send, then validated progress inside the
sample. Positive and negative controls cover successful exit→validation→live,
nonzero exit, unbound validation and stalled successful-exit timeout.


### One real cancellation after selecting an active child

Cancellation preparation keeps the bulk outer loop running while it establishes
an actual live owned child, using the same fixed50ms healthy-handoff observer and
remaining120-second workload deadline. Under the worker lock it freezes a fresh
selection snapshot, selects a live child, and attempts exactly one SIGINT **before**
setting the outer stop event. It never starts another file request itself,
reselects after a signal, sends another signal, or counts a natural completion as
cancellation. The selected child's original five-second exit watchdog and the
separate worker-drain measurement remain unchanged.

`cancel_no_active` (with fixed preparation reason and zero signal attempts) and
`cancel_raced_natural` (one signal attempt but natural status0) are distinct hard
failures. A failed child, unexpected exit, signal failure or exit deadline also
remains failure. Success requires the selected child to exit specifically by
SIGINT; it records one signal attempt, preparation wait, and selection counters.
The remote completion/slot-release observation is still unknown. Cleanup still
stops/drains workers after any failed cancellation preparation.

Controls demonstrate a healthy handoff followed by signal-before-stop, exactly
one signal, no reselect after natural completion, no signal when the selected
live observation has vanished, and immediate exhaustion/worker-error refusal.


### Relative clock and file-reply failure evidence

The existing main checkpoints and worker failure checkpoints now observe
`time.time_ns()` minus `time.monotonic_ns()` relative to this run's initial pair.
There is no sampling thread, extra timer, system clock change or file/network IO.
Constant-space evidence retains observation count, latest/minimum/maximum drift,
and the first checkpoint whose wall-minus-monotonic increment has magnitude at
least250ms. Values are only relative milliseconds and fixed checkpoint enums;
no absolute timestamp, PID, address, identity, path, body or stderr text is saved.
The250ms event threshold is diagnostic only and affects no acceptance decision.
The first failure freezes its clock summary before cleanup; a final summary also
covers cleanup, so a later event cannot replace the original observation.

Worker errors add only a bounded exit returncode (or null when unavailable) and
a relative fixed-stage clock observation. File reply refusal remains the same
hard failure, with one child invocation and no retry. Synthetic controls cover
normal clock progress, backward and forward wall adjustments, constant-space
reporting, whitelist rejection, bounded returncodes, frozen failure summaries,
and a failing real worker path that discards private stdout/stderr contents.

The existing product contract intentionally fails closed for catalog clock
rollback: `catalog/sources.rs::authorization_time` rejects wall+250ms below the
monotonic minimum, `catalog_minimum` retains its anchored high-water time, and
`file_ticket` uses that check before granting a selected file read. The existing
`clock_tolerance_never_revives_an_expired_grant` test and
`docs/architecture/resource-catalog.md` explain why an expired temporary grant
must not revive. Therefore simultaneous temporary file refusals after an actual
multi-second rollback are consistent with intended authorization protection;
this patch does not relax it, restart the service, refresh grants or replay Input.
The earlier co20f result retained only four file-reply assertion failures and
successful Host/Shell cleanup, so it cannot uniquely identify the actual cause.
A reversed external wall timestamp is supporting evidence, not a substitute for
the new in-process relative observation. The new observer also cannot distinguish
wall-clock adjustment from an abnormal monotonic source by itself; independent
BOOTTIME evidence remains useful. It never infers a whole-system outage.

### QA.1/G8 catalog and quiet observations

Each alone/coexist sample additionally performs one real authorized resource
catalog request and checks the published file's identity/generation and absence
of a second published but ungranted file. `catalog_ms` reports its nearest-rank
latency separately; the existing numeric gate still applies only to the original
three terminal latency metrics. This is resource discovery, **not filesystem
directory listing**, which remains uncovered by this CLI. The catalog precedes
each terminal transaction while the same fixed bulk workers continue running.
It does not claim the catalog operation itself overlaps validated bulk progress.

Two fixed one-second quiet windows (before workload and after cancellation/drain)
issue zero protocol requests and measure the same owned processes. CPU/FD/thread/
PSS observations are retained, without an invented idle threshold, return-to-
baseline, packet, wakeup, power or remote cancellation claim. Missing/replaced
process samples, decreasing CPU counters or invalid elapsed durations now fail
resource acceptance; missing PSS remains explicitly unknown. Linux is required.

Minimal Linux rerun (fresh private root each time):

```sh
python3 -BS tests/coexistence/verify.py --bins /explicit/release-bins \
  --root /short/new-private-root --source-commit EXACT40HEX \
  --storage-label local-disk --samples 20 --bulk-workers 1 --bulk-chunks 2048
```

For several simultaneous cold file request clients, preselect `--bulk-workers 3`
(or at most4) with a new root. These workers share one authenticated client
identity; they are not multiple guest-sharing identities or physical devices.
Cold subprocess gaps, exhausted fixed capacity, grant expiry, clock rollback,
and a natural-completion cancellation race remain possible hard failures.

### Separate controlled client cancellation

Default `--cancellation-mode natural` preserves the original race-sensitive
single-SIGINT check and natural-completion failure. Preserve those runs as-is.
Explicit `--cancellation-mode controlled-output` instead drains the measured bulk
workers, then launches one additional real file CLI request outside measurement.
Its private Linux stdout pipe must have verified capacity4096 bytes. Within a
fixed five-second preparation budget, the harness requires a full pipe, a live
owned child, sleeping state and Linux `pipe_write` wait channel. Only then does
it send one SIGINT and require actual returncode `-SIGINT` within five seconds.
No alternate child, second signal or request retry is used. Failure cleanup may
kill the child but never counts that as successful cancellation.

This intervention proves only cancellation of a real client blocked emitting an
already-started reply. It does not validate the incomplete reply, prove remote
work interruption/permit release, or change the unmodified coexistence timing.
Evidence labels the mode, capacity, pending byte count, wait state, signal count
and returncode, retaining partial evidence on failure. Run each mode in its own
fresh root and retain both results; unavailable Linux wait-channel visibility is
a failure rather than an inferred blocked state.
