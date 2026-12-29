# Distinguish the failed fixture from teardown refusal

This is test-side observation only, based on `02f6b32d3`. It changes no product
code, workflows, timeout, barrier duration, input dispatch or scenario contract.
The current Ready matrix still requires its held original reply and candidate
Ready to meet the unchanged 1.8-second synchronization premise. A barrier expiry
remains a hard failure, even if a later operation or another experiment succeeds.

## What is recorded

Every fallback leaf owns one bounded Timeline with the existing race_started
anchor and Python time.monotonic. Gate workers, release Events, main exception
handling, cleanup, and local stderr readers share it. It is in-memory until
finally; no timing record is written to NFS while the experiment is active.

`gate-timeline.json` contains:

- At most 512 event rows, each with only fixed event/operation/category enums,
  elapsed_us (nonnegative u64-clamped) and a cleanup boolean. Overflow increments
  a bounded dropped counter. This is incomplete evidence, never proof of absence.
- One frozen first_failure, with its first category/time/cleanup flag and a copy
  of the bounded event prefix. A subsequent cleanup failure cannot overwrite it.
- A final event list including cleanup. It is exported even when the existing
  cleanup body raises; cleanup_finished distinguishes completed from interrupted.
  An export failure or absent file is missing evidence, never a successful run.

Gate operations distinguish selected ordinary reads, the original selected Read
once its typed barrier exists, carrier sentinel probes, sibling reads/readiness,
input and receipt. Only classification labels are exported; no session/request
identifiers, cursor values, body, digest, address, cookie, grant or path is copied.
Gate records arrival, backend call start, fixed reply category, and client return.
Successful replies are `ok`; a known exact refusal may be session-missing,
expired or capacity. All other negative bodies map to node_refused, without
retaining their text. Transport closure is distinct from a negative Reply.

Barrier creation, arm, timeout, release request and observed release are separate
facts. The observed Release is still a normal threading.Event; its set/is_set/
wait behavior and the exact existing wait budgets are retained. Cleanup-triggered
sets and duplicate sets are labelled. Gate errors remain in the original error
list with the same handling, while the first error category is frozen separately.
A successful legacy pause also records arm/release without changing its 1.8s wait.

The client records candidate start/Ready/setup result, IP retirement, handoff
and binding restoration. For Ready matrix scenarios, owned middle/target stderr
is now drained with the existing bounded LocalTrace instead of live file writes,
then saved to the same private process-N.stderr paths. Fixed server result/refusal
markers join the same Timeline. Only the client's trace writes candidate-trace.json;
server traces cannot overwrite it. Server pipe times mean **local observation**,
not the exact instant of execution in Rust; use Gate IPC return and End ordering
to resolve causality rather than treating delayed stderr as an exact server clock.

The first main exception is classified before cleanup. The cleanup flag is set
before existing evidence snapshots and End calls. End begin/end (original or
sibling role only), fault reset, relay/Gate close, SIGINT request, forced kill
request and stopped-child observations preserve the existing cleanup ordering.
None of these events retries input or invents a settled receipt.

## Leaf failures and privacy

ready-matrix.json retains its existing pass/exit/business checks and adds only
`failure`: null on success, or a bounded enum such as fixture_barrier_timeout,
scenario_timeout, assertion_failed, scope_error, io_error, stream_closed,
interrupted, other or missing_evidence. It never copies an exception string,
traceback, stderr line, filename or request. An unknown/missing first-failure
record maps to missing_evidence rather than falling back to raw diagnostics.

Raw leaf traceback and process stderr remain solely in the existing private
experiment logs. Keep those privately for independent diagnosis; export only
reviewed scalar JSON. The old evidence files are not reinterpreted or replaced.

## How to judge the previously ambiguous failure

Look for barrier_armed -> barrier_expired -> first_failure before cleanup_begin.
Then inspect carrier_probe node_started/node_returned and End begin/end. A
negative Node reply after End/cleanup is separate from the original failure.
An EOF following barrier expiry is not node_refused. A server_refusal arriving
late through stderr alone cannot establish which came first. Missing IPC or a
full event budget must remain inconclusive.

The frozen first failure and final timeline allow these outcomes to remain
separate: fixture synchronization expired; Node refused before cleanup; transport
closed; or a refusal was observed after teardown. No outcome permits accepting
the original synchronized scenario without all its existing hard assertions.

## Independent real business blackhole control

The **existing** `fallback` case is the desired independent comparison. Its first
input and original receipt are confirmed before fault installation. Then the
selected native UDP destination and configured native Relay data are blackholed.
There is no held typed Read barrier or pause in this case. A real Read must
return its confirmed terminal reply through authenticated Peer Relay in the existing
five-second request budget. Existing checks require selected Peer stream traffic,
the same session metadata/PIDs, one Input/effect, the original receipt, a healthy
sibling and complete slot reclamation. No additional input is sent for the
comparison. It does not claim the held-original snapshot condition of native-return
or substitute for any Ready matrix case.

Use aligned frozen binaries, the existing UDP interposer/private Relay, and a
new private directory for each independent case:

```sh
python3 -B tests/peer-relay/fallback.py "$BIN/khor-peer" "$BIN/khor-node" \
  "$BIN/khor-session-host" "$BIN/private-relay" "$BIN/peer-relay-udp.so" \
  "$LAB/new-blackhole-business" fallback
python3 -B tests/peer-relay/fallback.py "$BIN/khor-peer" "$BIN/khor-node" \
  "$BIN/khor-session-host" "$BIN/private-relay" "$BIN/peer-relay-udp.so" \
  "$LAB/new-disabled-control" baseline
python3 -B tests/peer-relay/fallback.py "$BIN/khor-peer" "$BIN/khor-node" \
  "$BIN/khor-session-host" "$BIN/private-relay" "$BIN/peer-relay-udp.so" \
  "$LAB/new-synchronized-matrix" ready-race
```

The fallback must exit zero with a confirmed Read and selected peer_relay stream traffic, unchanged single
input side effect and reclaimed slots. Its timeline must have no barrier_armed.
The baseline is the existing expected-denial control with fallback disabled; its
own fixture exits zero only after proving no ungranted business result. The
synchronized matrix retains its independent strict verdict. Report all outcomes,
not a retry-until-green result. None of these real commands was run locally.

## Source-only controls

```sh
python3 -B tests/recovery/gate_timeline_test.py
python3 -B tests/recovery/runtime_gate_test.py
python3 -B tests/peer-relay/native_return_proof_test.py
```

Controls cover immutable first failure, cleanup refusal separation, normal and
cleanup release, finite event caps, whitelist rejection, private-body suppression,
fixed leaf fallback, operation classification and same-clock server pipe records.
The existing RuntimeGate negative/scoped IPC and native proof checks remain.
Source-only syntax/diff checks are required too; real native acceptance remains
the coordinator's independent task.

## Ready-race accounting after timeline18

The Ready branch has no new Popen, configuration write or explicit evidence-file
write between `barrier_armed` and candidate observation. It does still update two
**fixture-owned mmap control files in the run directory** after the original Read
reply is held. When that directory is NFS, dirty-page faults/writeback can consume
part of the unchanged 1.8s prerequisite. This is a concrete possible source of
fixture delay, not proof that it caused a recorded failure. Cold candidate TLS,
identity/grant reads and runtime preflight are real product work and remain in
scope; they must not be prewarmed, relocated or removed to meet the barrier.

New fixed `fault_install_begin` / `fault_install_end` events bracket exactly the
two fault-control writes and the associated in-memory gate flag. They add no
file I/O. `business-observation.json.segments_ms` distinguishes request dispatch
to buffered Node reply, buffered reply to injection start, injection work,
fault-installed to business response, and original request to business response.
Missing or reversed clocks produce null segments, never invented zero latency.
No storage location changes: controls and product state remain in the original
run directory. A memfd fixture variant is deferred rather than introducing
cross-exec ownership/FD lifetime risk into this narrow timing change.

The old Ready success check measured from **fault_installed**, after the held
original Read and both injection writes. It therefore did not by itself enforce
an original-request five-second SLA. The fixture now additionally checks from
`original_read_sent` through received success is strictly <5000ms. The old
fault-relative <5000ms assertion and original 1.8s typed barrier remain unchanged.
This is a stricter accounting check, not a new/restarted product budget. It also
includes Python send/receive observation overhead. A 4.8s fault-relative response
with .8s preceding work must now remain red at 5.6s overall.

For the existing timeline18 evidence: Turing ready-race-2 blocked-control had
~492ms between arm and locally observed candidate start; ready-race-4 blocked
control had ~813ms. These include native detection, any fixture injection delay,
real candidate work and local stderr observation scheduling. They are not direct
measurements of candidate execution start. ready-race-4 dual-UDP failed before
that barrier premise, so it must not be grouped as the same barrier-expiry cause.
`kill_requested` occurs during cleanup and cannot replace the frozen first
failure. Existing WSL clock-jump failures remain red; no clock reset, retry,
resampling or altered timeout is introduced.

Reverification uses the existing `fallback.py ... ready-race` entry on a new
exclusive run root and unchanged binary set; it still runs all four competitors.
Keep original NFS placement and the old failing samples. Compare injection
segments before attributing root cause. Product changes, if needed after this
measurement, require a separate proposal.

Lightweight controls (no binaries):

```
python3 -B -m unittest discover -s tests/peer-relay -p ready_timing_test.py
python3 -B -m unittest discover -s tests/recovery -p gate_timeline_test.py
```

The timing controls demonstrate that a fault-relative pass can fail the original
five-second budget, strict equality fails, clock reversal fails, and absent
injection segments stay unknown. No barrier duration or negative control is relaxed.
