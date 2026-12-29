# Candidate Ready and the original business response

This correction is based on `0b62ea8a1`. The preserved failing comparison and
its diagnosis below explain the change; they are not claims that UDP was a
working original carrier. The current three-case contract is:

- `ready-race`: restore the surviving original QUIC Relay path as well as both
  UDP gates after candidate Ready, then require the original Read exactly once,
  native result, and release of the unused candidate.
- `retired-ip-dual-udp`: restore both UDP gates while the surviving Relay remains
  broken. Require the actual handoff observation to prove the former IP absent,
  only one Relay path remaining and no progress invalidating the handoff; then
  require Peer result, exactly two safe Reads and exactly one Input.
- `ready-one-way-loss`: retain the independent return-UDP loss and blocked Relay;
  require no progress invalidating handoff and a hard Peer business result. Its
  original IP may remain present: losing its return direction alone is enough
  to prevent that carrier delivering the original business response.

The positive and retired-IP cases first establish the same QUIC connection over
the real Relay, then open UDP and observe a real Read on that same original
connection. Only the selected IP's STREAM transmit increment and that Read's
return STREAM increments between its own before/after snapshots count. The
return may use IP, Relay, or both; these directions are recorded separately.
The established Relay remains present. No other request is issued by that
client while these snapshots are taken. This
preparation is bounded by eight seconds and 64 safe Read observations. It does
not spend or extend the later five-second fault budget or 1.8-second Node gate.
The retired-IP case keeps both losses active until the current operation
actually reports its original IP removal before restoring UDP.

The existing `fallback.py ... ready-race` entry runs all three sequentially and
returns failure if any assertion or prerequisite fails. It writes per-case logs
and `ready-matrix.json`; the internal `--ready-matrix-child` selects only the
positive child. Existing workflow permissions and scheduling are unchanged.

The scalar handoff observation is enabled only for these owned test clients via
`KHOR_DIAG_TRACE`. It samples after the competitive select has decided, and never
changes routing, permissions, deadlines or inputs. If revalidation or real
primary progress changes the negative premise on another platform, that case
fails explicitly instead of accepting an arbitrary winner.

## Preserved comparison before the correction

At comparison commit `3af32ad21`, the original `ready-race` remained a positive
case: after the current operation's
`candidate_ready`, restore **both** client and server UDP gates, release the real
Node Read, and require `auto_direct_relay`. Its original five-second result and
four-second marker windows remain. The original test did not restore just one
UDP direction. The configured Relay remains blocked in that original scenario.

Two separately named controls use the same held Node Read and current Ready
boundary:

- `ready-one-way-loss` opens only outbound UDP. Return UDP and configured Relay
  stay broken; an authenticated Peer must return actual terminal data.
- `ready-race-all-carriers` also restores the configured Relay. The original
  business response must win after the candidate is already Ready.

A positive result must return the actual held Node snapshot, dispatch that
original Read exactly once, retain the native mode, and never restore the Peer
binding. Snapshot equality alone is insufficient: a Peer Read could observe the
same terminal bytes. Both controls retain the original Input receipt, exactly
one Input effect, unchanged Session metadata, a healthy sibling and slot cleanup.

Stderr is observed through a bounded local pipe; only after process shutdown is
it persisted at the existing paths. Marker observations are scoped to the current
operation. Typed Node barriers are session-scoped, have the unchanged 1.8-second
budget, and retain their actual first reply and dispatch count. An expired
barrier is a fixture failure, never a successful Peer handoff.

`business-observation.json` records scalar evidence on success or failure. Its
`passed` field is set only after all business, authority, identity and cleanup
assertions pass. Opening UDP gates does not by itself prove the original QUIC
stream returned business data. A failure in that original positive remained a
failure; none of the comparisons accepted either executor as success.

## Fixed four-case comparison, 2026-12-29

Frozen Node/Host/relay/UDP fixtures came from the coordinator's `resume01` set;
the Peer was the coordinator's `0b62ea8a1` build with `peer-relay` and `tasks`.
The independent run directory was
`$HOME/khor-netlab/qa2-ready-race-20261229-1/round1` on Turing. Each case ran once;
there was no retry-until-green. Its manifest records exact binary/source hashes.

| Case | Result | Actual business executor | Original Read dispatches |
| --- | --- | --- | --- |
| Unmodified `323dca679` ready-race | failed original native assertion | Peer | not instrumented |
| Preserved ready-race | failed original-once assertion | Peer | 2 |
| ready-one-way-loss | passed | Peer | 2 |
| ready-race-all-carriers | passed | native | 1 |

Both changed positives reached candidate Ready before releasing the held Read.
The failed positive had no RuntimeGate errors, one Input dispatch, and an equal
snapshot: the second Read demonstrates why equality alone cannot prove native
return. These results narrow the difference to carrier recovery but do not yet
establish whether native UDP had completed path revalidation or whether a native
business reply reached the client before handoff. That original positive remained
red until the investigation below established its retired-carrier premise.

## Why opening both UDP gates did not return the original Read

A fixed three-case diagnostic comparison used the retained `02d01a7fc` Peer
plus observation-only markers (`c8080113611c4dedf9ea1ed9c0955ce2aeabf75745569c590eaf65c30bc316d0`).
This is a diagnostic comparison, not exact-source acceptance of the new Host:
Host authorization changed after that baseline. The network recovery controller,
fallback controller and native remote-state implementation are byte-identical
between `02d01a7fc` and `0b62ea8a1`. Its outcomes match the uninstrumented comparison.
All child stderr streams were drained through local pipes, with scalar markers
timestamped in the receiving process; no live diagnostic log writes hit NFS.

Times below are milliseconds from releasing the actual held Node reply:

| Observation | Both UDP, Relay still blocked | All carriers restored |
| --- | ---: | ---: |
| Node reply write finished | 0.22 | 0.32 |
| Host final frame finished | 5.24 | 5.71 |
| Client first original STREAM chunk | absent before handoff | 8.50 |
| Client decision | handoff at 206.58 | native reply at 8.60 |
| Client original permission completed | no original reply | 10.93 |
| Second Read reached reply write | 310.99 | no second current Read |

At handoff the original path was absent, the only remaining path was Relay, and
no original STREAM chunk or EOF had reached the client. The single-direction
negative likewise handed off without an original STREAM response. When all
carriers were restored, actual STREAM progress cancelled the candidate and the
original response passed current permission checks before returning.

This follows the existing native lifecycle: `report_unresponsive_path` closes
and removes the failed IP path, keeps the established alternative, and schedules
the first original-address recovery probe for one second later. The accepted
path report preceded Ready in all three cases. Opening the UDP gates at Ready
does not undo that path retirement. The surviving Relay was still dropping real
data in the original scenario; its control Pong did not establish business
recovery. The Node and Host had completed their work, but that did not make the
original response readable on the client connection.

There is therefore no observed case here of an already received original
business response losing to the candidate. Changing the native recovery probe
schedule or handoff eligibility would change product policy and requires its own
justification and controls. That preceding comparison left the original dual-UDP assertion unchanged
and red. The current contract above keeps all three hard competitors, with the
original-name positive restoring the genuinely surviving carrier and the
retired-IP scenario separately requiring a proven handoff premise. Private timestamp evidence and the observation-only
patch are in the coordinator evidence directory `ready-race-coverage`, separate
from this test branch.


## Ready window and no-op notification controls

`4f277201a` anchors the existing observation window to the current revision's
first actual Ready handoff request. The original request deadline still bounds
the entire exchange. Real progress clears that Ready, and repeats cannot renew
its timestamp. `7e803313c` additionally uses `send_if_modified`: a Ready without
an eligible stall, an old revision, a repeated Ready, or a cancelled Ready sends
no watch notification. Thus the biased change branch cannot be fed by no-op
Ready requests while its timer is due. No payload is replayed.

The paused-Tokio test of late Ready ran against the old wait implementation and
failed one actual test (`late Ready consumed the old window`); the corrected
observer controls passed. The watch-notification test likewise failed against
`4f277201a`, then passed after the no-op fix, including 1024 repeats. The eight
controls cover permission denial, a total deadline shorter than the window,
progress cancellation and a new revision's fresh window. `test-util` is enabled
only in the existing development dependency; no wire or persistence format
changes.

The first fixed package was run for three predetermined repetitions of all
three competitors, plus the existing real `revoke` and `deadline-handoff` cases.
WSL local disk passed 11/11. Turing NFS passed 9/11: both failures were in the
first repetition, where the unchanged 1.8-second typed Node barrier expired
before candidate Ready. The remaining two repetitions and both additional
cases passed. These two prerequisite failures remain failures and are preserved;
the aggregate entry returned nonzero. No failed round was retried until green.
The final no-op-notification revision is independently recorded in its frozen
QA manifest and is subject to the same fixed cross-platform comparison.

## Current four-case matrix and candidate diagnostics

The current matrix is three hard business competitors plus the independent
`retired-ip-blocked-control`. Every row must pass; the continuing blocked old
A–B UDP path is not a substitute for the original dual-UDP restoration case.
The negative control now records `old_carriers_kept_blocked`, never
`carriers_restored`, because neither old carrier was restored.

With exactly `KHOR_DIAG_TRACE=1`, the foreground fallback emits fixed local
`peer_candidate` stages: candidate start, setup completion/failure, cancellation
by progress or primary/drop, primary priority, the primary-only wait, binding
restore start and Peer business start/completion. Candidate setup reuses the
existing SetupDiagnostics scalar snapshots: local admission, carrier prepare,
outer connect, upstream Ready, inner connect and their completed/in-flight counts
and elapsed milliseconds. Incomplete phase identifies where setup failed or was
cancelled; it does not expose a raw error. Upstream and inner setup can overlap,
so their times must not be added as independent serial legs. A missing completion
marker alone does not classify a transport failure. Logs contain no addresses,
IDs, grants, relay names, payloads or original error strings.

LocalTrace validates the stage vocabulary, preserves setup snapshots and writes
`candidate-trace.json` after process cleanup even if a prerequisite failed.
`business-observation.json` also includes stages observed before its snapshot.
Use these with the existing input-preparation and barrier errors to distinguish
no candidate start, pending setup phase, progress cancellation and primary wins.
No business, observation or 1.8-second barrier deadline was increased.

Before the bounded preparation repair, source review confirmed two primary-only branches: if preparation is
cancelled by progress (or setup fails), it returns `operation.await`; after Ready,
progress cancellation drops the candidate and also returns `operation.await`.
Neither branch re-enters preparation within that operation if the primary stalls
again. The outer request deadline still bounds the wait, and a later foreground
operation gets a fresh observation. This is a potential remaining within-request
coverage gap, not evidence that it caused the current missing-Ready samples.
The new `cancelled_progress` / `primary_only_after_prepare` and
`ready_cancelled_progress` / `primary_only_after_ready` events allow those samples
to establish whether that branch was actually entered. This patch changes only
diagnostics; candidate policy and limits remain unchanged pending that evidence.


## Bounded replacement after failed or cancelled preparation

The `dbdfb92ed` regression ran red independently on Turing: a first typed
ConnectionReset abandoned preparation although the original foreground operation
was still outstanding. Preparation now has at most two sequential starts per
`act_once`, shared across progress cancellation both before and after Ready.
The original operation future, original deadline, binding and action remain the
same. Input is never retried: a successful eventual handoff may only look up its
original Receipt. WriteReady that changes carriers still refuses to dispatch
Input, following the existing user-confirmation boundary.

The retry decision uses an explicit typed whitelist. Only connection Reset or
TimedOut, specific standard-I/O connection-unavailable kinds, and local lock
WouldBlock are eligible. Application closure, stream reset/stop, protocol errors,
policy mismatch, invalid/missing grants, malformed Ready and all unclassified
errors are not eligible. A Tokio/grant deadline does not grant another attempt.
The decision does not match error text or reuse the broader transport-failure
predicate. Each fresh attempt performs the existing authorization checks;
restoring the original view still verifies its original binding and writer epoch.
Failed/refused preparation is logged and never relabeled as successful recovery.

Between attempts the helper yields so the biased original operation is polled
first. A ready original reply or refusal wins without starting another candidate.
Progress cancels the prior candidate and its revision; another attempt must wait
for a **new** stalled revision. The two-start limit is per foreground segment,
not per revision. Preparation and waiting are bounded by the unchanged original
request deadline. No new handoff grace or extension of the 1.8-second fixture
barrier is introduced. Old carrier cleanup retains its existing slots until real
cleanup, rather than silently freeing capacity for the second attempt.

Candidate trace includes a fixed failure category with the existing setup phase.
The four Ready scenarios also enable opt-in tracing on their owned peer servers.
`candidate-server-trace.json` records fixed failure stages such as grant check,
slot admission, middle connect, target Ready, grant recheck and target terminal
check. These stages identify where refusal occurred; `protocol_or_policy` is a
conservative unknown/refusal category, not proof of a specific authorization
failure. Raw error strings and identifiers remain excluded. These diagnostics
are needed because the 14–35ms upstream-Ready failures alone do not establish
whether a transient connection failure or a genuine denial caused the close.

Controls cover transient failure then success, total two-attempt exhaustion,
permission/protocol refusal with no retry, original completion priority, progress
cancellation followed by a new stalled revision, Ready cancellation's spent
budget/old revision, and the original deadline. Existing exact Input, revoke,
cancel, receipt identity and four real-UDP competitors remain required.

## Precise refusal observations without changing authorization

The service emits bounded (256/process), opt-in `peer_refusal.check` observations
from an enum only. It preserves original errors and boolean decisions. Reports
separate request/scope shape, disabled service, identity read/change, record
read/missing/invalid, missing grant, actor/scope mismatch, not-yet-valid/expired
grant, pairing-admission change and terminal-grant change. Target validation
separates absent terminal service, session read/generation, Node metadata/read
call/refusal/output format and a genuinely exited session. `candidate-refusals.json`
contains only those fixed checks and a fixed middle/target/client-or-admin role.
The administrative grant commands are observed too; no request identity or
record content is retained. Unknown observation words fail fixture parsing.

Clock checks distinguish evidence I/O/missing data, epoch/digest mismatch, failed
sampling, boot read/change, continuous elapsed regression/overflow, wall drift,
already fenced state, replacement epoch race, missing/unusable clock owner,
mutex failure and retirement failure. No wall/boot values or epoch identifiers
are logged. The 2-second clock-drift rule, fencing, evidence format, record
transactions and grant deadlines are unchanged. M and B independently validate
read-only timed grants; using both does not consume either TTL or decrement a
shared grant count. Issuance holds the existing administrator transaction;
Guard protects its local anchor and retirement invalidates only the observed
epoch. Explicit reset or loss of continuity can still correctly reject an old
record. Current coarse upstream-Ready failures do not prove such a race.

`candidate-server-trace.json` now distinguishes `preparation_failed`,
`serving_error` and `serving_completed`. Normal outer closure after serving is
recorded as completion with no failure category. An `outer_closed` boolean records whether the old outer connection was already
closed when an error was returned; this does not infer who cancelled it. Errors during established
forwarding are retained as serving errors, rather than mislabeled as preparation
failures. The fixture does not turn any authorization refusal into success and
keeps the same strict handoff assertions and time limits. Use the precise check
and role to establish whether the 30ms grant-check failure is true expiry,
clock fencing, pairing/terminal withdrawal, missing authority or another record
failure before proposing a behavioral repair.

## Deterministic deadline entry and same-tick readiness

The former pending-candidate test used a real 10ms deadline. If scheduling paused
its task before helper entry, the correct no-start path returned None, rather
than the Elapsed that the test assumed. The paused-clock replacement explicitly
polls until the candidate has started, advances exactly 10ms, and still requires
Elapsed and one attempt. Already-expired entry separately requires zero starts.
The helper uses Tokio Instant consistently; production converts the same original
standard-clock deadline once. Test-util is a development-only dependency.

The additional `89cec6101` same-tick test ran red independently in both bare and
input-trace configurations: Timeout polls its inner future first, so readiness on
the deadline tick could escape the total-budget guard. The factory wrapper now
checks the original deadline before every candidate poll, including invoking
setup, and checks successful results again before accepting them. Late candidates
are dropped. A poll begun before deadline that returns a refusal keeps its
original error. The gate returns Pending for expired work and lets the **single
original timeout timer** supply Elapsed. It cannot allocate another five seconds,
advance the deadline, register a replacement timer or poll the candidate after
expiry. Paused controls assert the clock remains exactly at the original deadline,
that an expired factory is never called, that a Pending candidate is polled only
once before its timer expires, and that a refusal before deadline preserves its
original error type.

## Independent native-return proof

The `native-return` fixture now also retains the business proof originally
proposed in `f7aa9c985`, adapted to the current fixture. This is a separate
condition from the Ready matrix above: the candidate's carrier Ready sentinel
Read remains held while the **original** current Read must return.

Before the current Read, an authorized healthy sibling performs WriteReady.
Neither selected-session barrier may be entered or have any hits. The selected
Node reply must then be successful and contain actual PTY data. The carrier
preflight must independently reach its real Node reply while still held. These
use the existing eight-second prerequisite wait, 1.5-second carrier-entry wait,
and unchanged 1.8-second RuntimeGate barriers.

Return traffic is faulted as before. Recovery explicitly restores both UDP gates
**and the configured Relay** before releasing only the original reply. A retired
IP does not become ready just because UDP toggles reopen. Restoration is merely
a fixture prerequisite: success still requires the actual original Node snapshot
(including cursor/output metadata), native `auto_direct_relay`, exactly one
original Read and exactly one carrier preflight, within the existing five-second
business budget. An equal snapshot delivered by Peer is a failure. The candidate
must remain held and never have reached candidate_ready at confirmation.

Only after that confirmation is its preflight released. Existing shared checks
still require the original input receipt, exactly one Input/effect, immutable
session metadata/PIDs, a healthy sibling and complete slot reclamation. Counts
are checked again after the shared checks to reject late duplicate dispatches.
No product, authorization, timeout, matrix case or recovery policy is changed.
The first-reply/hits and session-scoped barrier mechanisms also cover the useful
`dad470bd6` historical comparison requirements; its corrected Ready contracts
remain untouched rather than reintroducing the old retired-UDP positive premise.

`business-proof.json` adds only scalar evidence: stage, confirmation flags,
dispatch counts, fixed mode and relative response duration. It never contains
the actual snapshot, output bytes, IDs, cookies, grants, addresses or digests.
It is finalized after owned cleanup and stderr collection, and `passed` becomes
true only if the business checks, shared invariants and cleanup completed without
an active exception. A business failure keeps passed=false. A cleanup failure
may prevent this file being finalized at all; missing evidence is not a pass.
Existing return-observations.json, per-process stderr and normal summary remain.

Source-only lightweight controls (no service binaries):

```sh
python3 -B tests/peer-relay/native_return_proof_test.py
python3 -B tests/recovery/runtime_gate_test.py
```

The pure controls reject missing/refused/changed snapshots, an equal Peer
snapshot, zero/repeated/malformed dispatch counts, candidate release/Ready,
barrier failure, sibling interference, incomplete restoration, and the exact
5000ms boundary/non-finite durations. RuntimeGate separately checks real local
fixture IPC with sibling and legacy/WriteOffer negative controls.

Independent Linux acceptance, with aligned frozen binaries and a **new private
root** for every run:

```sh
python3 -B tests/peer-relay/fallback.py "$BIN/khor-peer" "$BIN/khor-node" \
  "$BIN/khor-session-host" "$BIN/private-relay" "$BIN/peer-relay-udp.so" \
  "$LAB/new-native-proof" native-return
python3 -B tests/peer-relay/fallback.py "$BIN/khor-peer" "$BIN/khor-node" \
  "$BIN/khor-session-host" "$BIN/private-relay" "$BIN/peer-relay-udp.so" \
  "$LAB/new-ready-matrix" ready-race
```

Require exit zero and business-proof.json passed=true for native-return. The
existing Ready matrix must also pass independently; this enhancement cannot
substitute for its positive/negative carrier assertions. Record binary/source
hashes with the evidence. Neither acceptance command was run on the source-only
Mac checkout.
