# Three/four-source original connection and sibling investigation

The three-source real PTY `pool28s3/run1` remains a real acceptance red: native
report accepted did not produce a reply inside the original five seconds. Two
other three-source successes and three four-source successes do not erase it.
Existing evidence lacks both sides' actual path indices, so neither different
homes nor a particular return-path bug is established yet. This independent
fixture and optional original-CLI observation collect the missing distinction;
they do not declare that red fixed.

## Independently execute the transport-only sibling cases

Build the exact library test executable on the authorized Linux executor; the
existing peer-relay features and existing TCP scope library suffice:

```sh
cargo test --locked --offline --features peer-relay -p khor-network --lib --no-run
python3 -B tests/network/single_relay_cause.py --suite pool-siblings --test-bin EXACT_KHOR_NETWORK_UNIT_TEST_EXECUTABLE --tcp-scope EXISTING_TCP_SCOPE_SO --root NEW_PRIVATE_POOL_SIBLING_ROOT
```

This fixed suite runs `native_pool_three_original_sibling` and
`native_pool_four_original_sibling` under
`p2p::recovery_tests::single_relay_cause::pool_siblings`, each in a separate
child and private case directory with new keys, Endpoints and Relay servers.
No case continues another's session or effect. The default `--suite single`
retains all four prior single-source controls and their real/unsupported status.
The pool positive/investigation integration-test executable remains independent.
Add `--observe-pool-routes` in a fresh root for the same optional network-layer
bounded indices as the real CLI run; this switch requires the pool sibling
suite and changes no native/product recovery decision. Its absence is checked
for no unsolicited pool-route records. Keep observed/unobserved actual outcomes.

The shared preflight validates one frozen set of exactly three/four owned IPv4
loopback ports and the already-loaded TCP sidecar, then verifies one excluded
owned receiver is refused. Extra denied attempts or any excluded accept are red.
Missing binary/library rejects before writes, sockets or child launch. No new
UDP transport, gateway mapper, discovery/publisher, proxy, public service,
dependency or system setting is used. Configuration is a genuine private V1
`self_hosted_auto_pool` file loaded once; no origin, RelayMap, credential or
permission changes during recovery. The fixture uses credential-free owned HTTP
Relays plus real native peer TLS. Its literal loopback/no-IP Endpoint bind is a
test seam, not production NativeAuto interface-binding evidence.

## What is actually exercised

One original caller Endpoint and one original target Endpoint establish two
distinct native QUIC connections to the same authenticated peer: status primary
and terminal-protocol sibling. They share the same loaded pool and device gate.
Both warm, then must actually select the same Relay carrier; that selected source
must be the target's connected home. Otherwise the fixture fails preparation
instead of relabeling an unrelated source as the failed carrier.

Inside **one unchanged five-second absolute budget**, both original exchanges
open a stream and submit their respective fixed read-only body exactly once.
The target counts each dispatch, holding both responses through an explicit
watch latch. Only after both original streams really dispatched does the fixture
stop their actual selected Relay process. It then releases the target responses.
Both pending original exchanges use ordinary real
`OpenedConnection::exchange_until` recovery; the fixture never calls prepare,
report, network-change, source withdrawal, redial, QUIC close or stream reset to
manufacture success. Native recovery's bounded fresh transport observations are
still its own code, not additional business submissions.

A green requires both real original replies inside that same budget, one dispatch
each, the same original caller/target identities and four native connection
allocations, both sides' original connections still open, client selections on
approved surviving sources, all policy checks and bounded clean teardown.
Both original target owners are explicitly retained for inspection, as in the
prior native cause controls; no replacement target connection can substitute.
The connections share the failed carrier and can both be temporarily interrupted;
this does not label a carrier outage as uninterrupted network health. It proves
whether the original sibling stream is reset/closed or actually survives and
replies while the primary recovers.

There is no PTY, Host grant, Input or file side effect in this sibling fixture.
The real PTY `relay_pool.py --sources 3` and `--sources 4` groups separately prove
original Shell/Input/receipt/effect/revocation and all configured-source controls.
They do not put these sibling streams into that exact CLI/PTY process; that
combined integration remains unproved. Never substitute either artifact for the
other, or manufacture a PTY proof from transport-only counters.

## Evidence and current failure decisions

The result exports fixed outcomes, actual before/after selected source indices
for both sides of both original connections, caller/target connected-home indices,
one dispatch each, original-open/ownership flags, per-operation probe counts,
actual selected-source stop, cleanup and at most 64 stages on one monotonic clock.
Indices are local to that case's frozen pool, never global source priority.
Different local homes or surviving selections are allowed when real replies work;
a connected home or accepted native report is not itself a real reply.

Per-case/total durations and `phase_times` separate actual selected-Relay shutdown
from original primary/sibling completion. A deadline does not acquire a
stop-to-success duration. Optional native route records stay bounded to 48 across
the two Endpoints, use weak ownership and expose no URL, address, native ID,
body, key or private error. Their per-Endpoint clocks and serialized stderr byte
order are recorded honestly; missing/limited observations remain unknown.

All real return codes and red/partial outcomes remain visible. One successful
sibling with a failed primary is partial isolation evidence, never an overall
pool pass. Concurrent probes share the real existing device lock and semaphore:
if that produces unavailable observation or asymmetric progress, report it and
diagnose before proposing product changes. Do not stagger requests to evade
that condition, raise the budget or replay either body.

Cleanup releases held responses only after classification, closes original
Endpoints and surviving Relay servers, and aborts/joins all owned server tasks.
The stopped Relay is not restarted or replaced in this pool experiment.
A missing cleanup record is unknown/red. The existing 30-second collector
watchdog bounds each entire child; a timeout never counts as confirmed cleanup.

## G4 substantive remaining scope

1. **Blocking:** explain and repair the preserved three-source real PTY red with
   actual bidirectional route/progress evidence, then rerun original 3/4-source
   gates; no all-pool pass is claimed now.
2. Independently execute these concurrent same-Endpoint sibling controls and
   observed/unobserved comparisons. Public/WAN partitions, production-bound
   NativeAuto direct-IP learning and exact PTY+sibling integration remain separate.
3. Pool HTTPS/custom-root recovery and credential withdrawal during already-live
   Relay registrations need distinct evidence. Different custom CA roots remain
   deliberately rejected, not silently merged. Startup/reopen disable and
   pairing/resource revocation remain existing distinct contracts.
4. Controlled self-hosted Pkarr HTTP, proxy/redirect/TLS allow sets and mDNS are
   not implemented by a Relay pool. They still need the previously identified
   upstream controlled-HTTP seam and separately approved scope; no public lookup
   fallback or new dependency is enabled here. Literal IP fixtures do not prove
   OS DNS/privacy behavior.
5. Upstream automatic choice among approved sources is not a configured preferred
   source/order/dwell policy. Force remains one source; no inert preference switch
   or public default is introduced. G6/G7 interface/idle claims need their own
   experiments and are not inferred from these results.

Local source-only checks:

```sh
python3 -B tests/network/pool_sibling_observation_test.py
python3 -B tests/network/single_relay_cause_test.py
python3 -B tests/network/pool_observation_test.py
rustfmt --check --edition 2024 crates/network/src/p2p/recovery_tests/single_relay_cause.rs crates/network/src/p2p/recovery_tests/single_relay_cause/pool_siblings.rs
```

The preserved first `g4sib28` attempts ended before warm/selection/fault because
the test incorrectly assumed status always negotiated `ALPN`. Real automatic
`connect_native` prefers `STATUS_PROGRESS_ALPN`, and the target explicitly
supports it. The correction requires server/client primary ALPNs to agree within
that existing two-member status set; sibling still strictly matches terminal on
both sides. This does not relax identity, stream, fault, reply or deadline gates.
Optional observation maps both existing status forms to the same fixed `status`
class without exporting protocol bytes. A fixed `phase` enum now distinguishes
policy/bind/connect/target-binding/warm/carrier preparation from actual exchanges
and policy completion, so another pre-injection fixture failure cannot silently
be described as production failover failure. Earlier attempts remain retained
as fixture red, not actual injected carrier loss.

### Response queue, acknowledgement and fixed post-deadline profiling

The observation-only follow-up records per original target response: write begins,
both prefix/body `write_all` and `finish` submitted, and real `send.stopped()`
acknowledgement, peer STOP or native error. `responses.at_classification` is frozen
when both original operation results are known; `responses.final` can include
later STOP/cleanup effects. Submitted is not acknowledged and neither alone is
a successful authorized business reply. The full actual original reply remains
mandatory. No error string, peer STOP code, response body or identity is exported.

Read-only `transport_profiles` retain the original public PathList snapshots
and collect the selected original path's counters even after retirement, plus
current path counters at before-fault and result-classification points. The
original snapshot is explicitly labelled original, never a current selected-path
claim. It retains final statistics only; no native path/connection lifetime or
route is changed. Profiles expose finite source indices, STREAM/UDP receive/loss
counters and measured RTT milliseconds, with at most twelve fixed role/phase
records and nine paths each. Four original connection owners remain the same.

For a separate diagnostic run add `--profile-after-deadline` to the pool sibling
command. Only failed business cases hold the four existing connections through
the already-frozen five-second deadline and take one extra read-only snapshot at
its fixed +2 second point before cleanup. No request, replay, stream, ping or
late read is added. Both operation results remain irrevocably classified by the
original deadline; post-deadline data can never turn red green. The original
product timeout already cancels its wire stream, so a later STOP is an expected
cancellation observation, not evidence that STOP caused the earlier loss. This
profile does not prove what an uncancelled late application read would return.
Missing counters or incomplete acknowledgement remains unknown.

The preserved `g4sib28b` failures have one dispatch each before the carrier stops,
with old identities open and new path UDP activity, but terminal STREAM progress
can remain absent through deadline. These observations motivate separating the
application submission from native loss/requeue/drain timing; they are not proof
that different homes caused it. No vendor change or replay is introduced by this
observation commit.

### Isolated pool probe gate correction

A separate recovery commit corrects an independently demonstrated concurrency
problem: `Recovery::probe` acquired the peer's shared DeviceGate with try_lock
and retained that guard through its bounded TLS connect await. A sibling's
observation could therefore immediately be unavailable (`sibling_probes=0` in
one preserved real failure), even though the Endpoint's probe semaphore permits
two independent observations. This is not a claim that it explains every
submitted-response loss or fixes the three-source PTY red by itself.

Only the explicit pool now copies the immutable route/address, generation and
retirement flag under that lock, releases it before the same bounded transport
observation, and reacquires/rechecks the exact snapshot afterward. A busy lock,
closed owner, changed generation/address or retired route remains unavailable.
A new handshake is not a business reply, is closed after observation as before,
and never carries either original body. The two-slot semaphore, original
permission checks, quiet/progress counters, native weak-allocation/generation
path guard, attempt bound and original request deadline remain unchanged.
Non-pool/force/default/legacy retain the former guard lifetime and eligibility.

The deterministic unit control keeps an observation future pending while another
acquisition checks the shared gate: the pool permits it; the legacy negative
control still excludes it. Another control changes generation, address and
retirement individually and requires the stored snapshot to reject each change.
The real concurrent original-stream fixture remains the required regression;
probe success, new paths or this unit test cannot replace its two actual replies.
No iroh/noq vendor change is made by this correction. Lost queued STREAM data
and late path drain/requeue timing remain independently profiled rather than
addressed with a forced replay or guessed timer change.

The ACK observer uses the locked public `noq::SendStream::stopped() -> Stopped`
owned future, then immediately drops the finished writer at its former lifetime
boundary before awaiting that observation. It does not keep the application
SendStream alive until ACK. Existing four connection owners were already held
by the fixture. This preserves the original finished-writer drop behavior while
adding no transport mutation or business retry.

Public native control-frame counters are now included per original/current path
and as connection totals: PATH_ABANDON tx/rx and PATH_STATUS available/backup
tx/rx. A locally removed path or a tx counter alone is not proof that the peer
received abandonment; compare the peer rx counters and subsequent loss/STREAM
progress. Totals include retired paths that no longer appear in current lists.
The counters add no frames or protocol action. Older profile rows remain readable.
The observed distinction between an old path still present (unretired) and a
removed path with later loss/requeue is retained; they are not conflated into a
single drain hypothesis.

### Separate known-carrier native control (no vendor change)

Keep the original automatic suite unchanged and independently runnable:

```sh
python3 -B tests/network/single_relay_cause.py --suite pool-siblings --test-bin EXACT_LIB_TEST_BIN --tcp-scope EXISTING_TCP_SCOPE_SO --observe-pool-routes --profile-after-deadline --root NEW_AUTOMATIC_ROOT
python3 -B tests/network/single_relay_cause.py --suite pool-native-controls --test-bin EXACT_LIB_TEST_BIN --tcp-scope EXISTING_TCP_SCOPE_SO --observe-pool-routes --profile-after-deadline --root NEW_NATIVE_CONTROL_ROOT
```

The latter selects only the two new ignored tests
`native_pool_three_known_carrier_guard` and
`native_pool_four_known_carrier_guard`. The original default single suite,
automatic two-connection pool suite, full historical investigation and real PTY
gates remain separate with all actual red results. A native-control green is
never an automatic G4 pass or permission to ship this test intervention.

This is a test-only comparison of the application-monitor path versus the
existing native prepare/report path after a *known actual owned carrier stop*.
Both use identical immutable approved configuration, original peer/Endpoint and
four native connections, one read-only body per original stream, the same
five-second absolute budget, physical carrier stop and target reply release.
The native control disables only the application monitor in these two diagnostic
exchanges (including its fresh-observation/quiet waiting); ordinary wire framing,
policy/permission barriers and actual body validation stay in place. Thus it
isolates that combined stage, not solely one timer or one handshake in isolation.
It changes no production call path, config/default, production library dependency, iroh/noq
source, PTO, ACK policy or application retransmission behavior.

Before intervening, the control requires the original client and target reply
carriers to be the same actually stopped source. Both original requests must
already have dispatched once. Both target responses must have successfully
submitted and still await acknowledgement, and their old-carrier STREAM counters
must have advanced beyond warm setup. This is observed with at most fifty local
5 ms counter reads inside the original deadline; no request or native action is
retried. These are path/connection emission counters, not packet IDs or a claim
of physical delivery. If genuine in-flight evidence is absent, preserve
`response_not_inflight`/red rather than manufacturing the condition.

For each original connection, run the existing public
`prepare_alternative_path` once (at most 750 ms within the remaining budget),
then the existing public `report_unresponsive_path` once (at most 500 ms within
the same remaining budget). Both controls run concurrently. The report keeps
the real original weak handle/path, peer identity, pre-request transmit count,
one actual old-path UDP receive snapshot and native generation/deadline guard.
A receive race is allowed to reject it; the control never refreshes and retries
until accepted. If the original operation already finished, received STREAM
progress or consumed response bytes, it records invalidation and declines the
intervention. Actual policy changes also decline it. No healthy-progress proof
is bypassed to force retirement, and no QUIC connection is explicitly closed.

`control=known_carrier_native`, per-flow `manual_*` enums and fixed prepare/report
stages distinguish this intervention. A passing diagnostic needs both native
reports actually accepted **and** both original business replies before the
unchanged deadline, one dispatch each and all four old allocations still open.
Prepare success, probe success, report acceptance or a late response alone is
insufficient. Product cases carry `control=product` and `manual_*=not_requested`.
Invalidation/rejection, a missing intervention or either failed body stays red,
with actual statuses retained. The original and affected/healthy sibling controls
remain independently available; the native control does not close a healthy
sibling to make the primary succeed.

The deterministic negative control refuses already-finished operations,
application response progress and old-path STREAM receive progress. Export
controls reject prepare-only/rejected/invalidation-as-success, absent in-flight
submission evidence, probe use in the monitor-disabled control, or either
business deadline. Compare ABANDON reception, old loss/requeue and new STREAM
progress with the preceding observation-only commit before proposing any product
change. Even a difference cannot alone prove all earlier reds had one cause.

### Independent late-witness control

```sh
python3 -B tests/network/single_relay_cause.py --suite pool-native-ready --test-bin EXACT_LIB_TEST_BIN --tcp-scope EXISTING_TCP_SCOPE_SO --observe-pool-routes --profile-after-deadline --root NEW_LATE_WITNESS_ROOT
```

This fixed pair adds `native_pool_{three,four}_late_witness_guard`. It does not
replace `pool-siblings`, the immediate `pool-native-controls` pair, the historical
matrix, or real PTY acceptance. Turing's immediate pair remained 10/10 red: both
750 ms preparations rejected, both original reads reached their original deadline.
In the inspected sample a later validated path appeared after the prepare window.
That observation motivates this separate experiment; it is not a successful
prepare or proof of recovery.

Each flow subscribes to the **same original connection's public path events
before its single prepare call**, snapshots all already-existing PathIds, and
polls concurrently with that at-most-750 ms call. Only a fresh `Opened` for a
new PathId on a different, explicitly approved Relay can witness establishment.
`Selected`, home changes, known hints and path-list changes never substitute.
Lagged events, exhausted 32-event budget, closed stream/witness, unapproved
source, or absent witness remain red; there is no resubscribe or inferred success.
After prepare completes, a bounded nonblocking drain rejects queued lag/close,
and the witnessed path must still exist on that same original connection.
All raw PathIds and addresses remain private; exported evidence contains only
`prepare_reply` (true/false/null), `fresh_opened` and fixed stage/error enums.
The actual prepare-return and Opened times are independent. False remains false.

Witness waiting ends 500 ms before the **original five-second absolute deadline**,
reserving that remainder for at most one existing guarded native report. Both
original bodies, one dispatch each, four original open allocations, no probe or
replay, policy checks, in-flight submission and original-progress invalidation
remain required. The optional two-second post-failure profile cannot accept a
late body or change the frozen classification. This test alone is not a product
recovery fix or an automatic G4 pass.

Only a test dependency on the already-locked `futures-lite = 2.7.0` is added to
consume the public event stream; no new package/version, production dependency,
vendor patch or transport action is introduced. Local verification is Python
mock/negative controls plus rustfmt; Linux compilation and the real isolated
Relay runs remain independent acceptance tasks.

A possible production design must bind a fresh validated witness to the same
peer, original allocation, monitor round/generation and absolute deadline, and
retain every progress, permission and native report guard. This experiment
starts with a known owned carrier stop and disables the application monitor;
therefore even a green pair would not establish that production failure
recognition or concurrent monitor scheduling fits the unchanged automatic gate.
Do not add event waiting to production until the independent automatic control
and this diagnostic distinguish that prerequisite from retirement/requeue delay.

### Existing-witness prepare recognition red control

```sh
python3 -B tests/network/single_relay_cause.py --suite pool-native-existing --test-bin EXACT_LIB_TEST_BIN --tcp-scope EXISTING_TCP_SCOPE_SO --observe-pool-routes --profile-after-deadline --root NEW_EXISTING_WITNESS_ROOT
```

The original automatic, immediate-750 ms and late-witness suites remain fixed,
separate and runnable. Turing's late-witness pair completed 10/10 runs (20 original
bodies), all with actual prepare=false followed by fresh Opened and original
reply, around 1149–1311 ms. This is diagnostic evidence, not automatic acceptance.

This new pair first follows the same physical stop/in-flight evidence and fresh
original-connection Opened checks. The witness must be a different configured
Relay from the actually stopped selected carrier; every pre-existing PathId is
excluded. It then calls the **same public prepare API once more**, at most 750 ms
inside the original deadline with 500 ms still reserved. This second call is the
experimental variable, not a request/body replay. Only a true second reply may
proceed to the same single native report. Export `existing_prepare` keeps each
true/false/null reply separately from first `prepare_reply` and `fresh_opened`.
False is `existing_prepare_rejected`/red even when a fresh validated path exists.
All four old allocations and both actual original business results are still
required. No unrelated already-existing standby is used to infer readiness.

The concrete hypothesis is narrow: production currently repeats preparation up
to five times, but the vendor's already-ready fast path recognizes IP↔Relay only.
An approved different Relay on the same connection may already be validated when
a new prepare starts, while `open_path` on that existing route emits no new
Established event to finish the new pending preparation. The repeated call can
therefore consume another window without recognizing the late witness. This
control tests that hypothesis; before a real result it remains a hypothesis.
No product or vendor change is in this control commit. The same five-second
budget, original permission/progress guards and no-replay boundaries remain.

### Automatic monitor observation (no recovery behavior change)

Turing's `pool-native-existing` control disproved the proposed already-ready
vendor bug: all 10/10 runs recognized the fresh original validated path on the
second prepare, true in roughly 5–7 ms, and delivered both original replies.
The existing vendor ready predicate is therefore **not changed**. Historical
automatic reds, immediate-prepare reds and late-witness/existing-witness results
remain separate. They do not yet identify which automatic stage misses its
available budget.

Use the same `pool-siblings` command with `--observe-pool-routes`. The existing
explicit CLI `--observe-network` flag also enables this additional QA evidence
for real PTY; defaults and all tests without observation remain unchanged.
Only monitored framed exchanges in an explicitly configured pool qualify.
No new configuration knob, dependency, vendor patch, sampling task, socket or
recovery attempt is added. Status and terminal are negotiated fixed classes;
slots are process-local exchange ordinals, **not** native connection identifiers
and not the separate `pool_route` connection slots.

Each process admits at most eight observed exchanges (warm exchanges count),
with at most 64 fixed scalar checkpoints each. Records use the same process
monotonic origin, permitting both simultaneous original exchanges to be compared.
Collection reads only existing atomic phase/delivery counters and existing
window values; it uses a preallocated buffer and `try_lock`, no await, native
path read, blocking lock, formatting or IO. It changes no select priority,
permission, deadline, probe semaphore, monitor branch or recovery action.
Cancellation/close only moves the bounded scalar batch through `try_send` to a
detached bounded writer; it never waits for IO, flush or join and retains no
Endpoint/Connection owner. The thread exists only after explicit QA observation.
Writer failure, process exit before publication or exhausted slots can leave a
batch absent; absence is `not_observed`/unknown. `complete=false` explicitly
marks overflow or collection contention, never a passing recovery condition.

`pool_monitor` batches are validated by `pool_observation.py` and exported as
`monitor_observation` by the same independent sibling driver. Real PTY's existing
`PoolObservation` exports them as finite `pool_monitor` events. Raw stderr remains
private. No payload, error text, address, ID, URL or credential is collected.
The data is diagnostic and never overrides original business results.

| Readout | Meaning |
| --- | --- |
| `exchange_begin` / `exchange_end` | Same observed original exchange; final outcome distinguishes reply, deadline, request/permission error and cancellation. |
| `prepare_begin` / `prepare_return` | Actual call boundaries and ready/rejected; `budget_ms` is its existing budget. |
| `prepare_refused=capacity_busy` | Native preparation did not run because the existing two-slot limiter refused. |
| `permission_begin` / `permission_return` | Existing permission callback boundaries; errors retain the original error and final outcome. |
| `probe_begin` / `probe_return` | Actual fresh-observation interval and fresh/silent/unavailable result. |
| `probe_refused` | Existing limiter, device lock, closed route, unavailable approved hint or post-handshake route recheck refusal. |
| `progress_reset` | Application, shared delivery, post-prepare/probe, or original carrier STREAM/shared progress reset the existing quiet observation. |
| `quiet_wait` | Existing initial or measured quiet window, with its actual milliseconds. |
| `monitor_confirm` | Existing transmission proof result, never application success. |
| `report_begin` / `report_return` | Actual guarded report and acceptance/rejection; `report_skipped` records shared progress or missing original path before any native report. Missing end can mean the competing original operation returned/cancelled first. |
| `monitor_restart` / `monitor_exit` | Existing re-observation after rejected report, capacity/budget exit, handoff, or subsequent wait on the unchanged original request. |
| `phase` / `delivery` | Existing atomic phase 0–3 and connection delivery counter; neither is an identity or authority. |

Compare per-flow begin/end spans and reset reasons, then the existing native
control/route counters and original response submission/ACK snapshots. A true
prepare or native report still does not replace either actual status/terminal
body. The sibling driver must retain one dispatch each, all four original open
allocations and the original five-second budget with no input/body replay.

### RED: recovered request ACK elapsed is not a network RTT sample

The automatic observation identified an application-side timing-input defect,
not missing prepare receipt: sample01 status prepared at 1011.9 ms, observed its
request ACK around 1041 ms, reset progress at 1045.9 ms, then waited a newly
computed 1561.5 ms quiet period before reporting at 2831.6 ms. Sample04 terminal
showed the same pattern with 1527 ms quiet. The current code feeds request-start
to ACK elapsed (including outage/preparation) back as an RTT and starts another
full quiet interval from the ACK progress. Permission and prepare-return delays
do not explain those additional intervals. The unobserved automatic red remains.

The RED commit extracts exactly the existing `initial.max(elapsed_to_ack)` input
and adds deterministic Rust regressions in `p2p::recovery_ack::tests`. It does not
change production quiet, progress, guard, deadline or transport behavior. The
first two tests intentionally fail until correction. Before-ready ACKs, missing
native evidence, unprepared and non-pool cases retain the conservative elapsed
input; real high native or initial RTT must continue protecting original data.
Run the exact Linux library test binary with `p2p::recovery_ack::tests` (ordinary
non-ignored tests). Mac checkout remains source-only; the RED was not compiled
locally. This defect does not explain away the separate post-report native drain
and retransmission delay or justify changing any Noq PTO.

### GREEN: scope corrected RTT input to a recovered ACK on its original exchange

The correction keeps the same original `wire` operation and adds per-exchange
atomic receipt ordering only for monitored framed explicit-pool traffic. A true
public preparation result for that original weak connection marks ready; a
false/refused result does not. The first request-ACK observation before ready
permanently keeps the old elapsed input, even if prepare succeeds later. Only
ready observed first, followed by the first ACK observation, permits collecting
native RTTs from that same original connection. These are application observations
of public receipts, not claimed kernel/physical packet timestamps. An ambiguous
or early ordering remains conservative, and no subsequent ACK or prepare refreshes
that first sample.

The bounded current native path set must be nonempty, have at most eight members,
and obey the unchanged configured route allow set. All native RTT samples must
be nonzero and representable. Take the **maximum across all registered paths**,
including a slower original carrier, never just the new low-RTT route. Empty,
unknown, oversized, unauthorized or overflowing evidence falls back to the old
request-start-to-ACK elapsed value. The initial native RTT remains a lower bound
via `max`, preserving real high-latency protection. A current Fresh/Silent probe
proof is still required before the corrected input can be used.

Only that measurement input changes. Actual ACK and STREAM progress still reset
the quiet observation; every original quiet formula/floor, concurrent-progress
protection, permission callback, native receive/transmit guard, report/retry cap,
shared semaphore, cancellation and absolute deadline remains in place. The sample
is not an unhealthy-path verdict and grants no reporting authority by itself.
Non-pool, unmonitored, unprepared and missing-evidence behavior remains unchanged.
No vendor, dependency, PTO, path timer, target, connection or business body is
replaced; no request or input is replayed. The immediate and late native controls
and every prior automatic red remain independently runnable.

The existing opt-in monitor adds `rtt_input` with `recovered_native` versus
`legacy_elapsed` and its actual milliseconds. Use it alongside `progress_reset`,
`quiet_wait`, `report_return` and **both real original replies**. The pure
`p2p::recovery_ack::tests` now cover late/early ACK ordering, no-ready/missing/zero/
overflow evidence, no refresh, high initial/native RTT, conservative path maximum
and non-pool behavior. Local checks are Python controls, rustfmt and diff review;
Rust compilation, those RED→GREEN tests and grouped automatic/long-RTT acceptance
must run independently on Linux. This correction cannot by itself promise that
all remaining post-report drain/retransmission cases meet five seconds.

### Passive actual-sender milestones within the existing profile window

The same `pool-siblings --profile-after-deadline` command now also records a
`sender_observation`; no additional flag, process, connection, file, startup IO,
packet, ping, write, affinity change or native action is introduced. Default-off
runs allocate no sampler. The two sources are the actual existing target-side
status and terminal connections and their already-retained original path lists.
No additional connection owner or finished SendStream is kept alive. Existing
request bodies, response submission/finish and ACK/STOP observation stay intact.

Sampling starts only after the existing physical fault/release and uses actual
submitted/acknowledged/stopped state, not a planned response. The nominal interval
is 50 ms, bounded by the same original absolute deadline; only the existing
failure-only profile continues to `original_deadline + 2 seconds`. There is no
additional acceptance period, retry, or late-response success. The original
read-return instants remain the business timing evidence. On successful runs the
passive loop may settle within one sampling interval after both operations finish;
that settle time is not counted as successful business latency. Under scheduler
load observation precision can be worse than 50 ms; use actual `at_ms`, not a
promised hard sampling bound.

At most 24 rows capture first changes for each real sender: submitted, original
STREAM emission beyond warm setup, connection PATH_ABANDON reception, original
path removal from the current list, old-path loss growth, STREAM emission on a
different current source, new flow blocking, and actual ACK/STOP completion.
Additional snapshots mark the original deadline and the already-existing end of
the two-second diagnostic window. Multiple simultaneous milestones share one row;
record loss/oversized native sets are explicit `overflow`. These observations
are buffered in memory and serialized only with the existing final report.
They never alter the original success conditions or turn late STREAM emission
into a delivered business response.

Each snapshot uses public sender statistics: cwnd; sent/lost packet and byte
counts; STREAM, UDP, ACK/PATH_ACK, flow-control, STOP/RESET counters; and native
RTT. Source values are only finite approved-pool indices, with no path/stream/
connection ID, URL, address, error text, content or credentials. The connection
ABANDON count does not identify which path a frame named; interpret it alongside
the exact original path's presence and its retained statistics, not as a guessed
per-path receipt. `new_stream_sent` counts native frames on other current sources,
not a new business request or proof of application completion.

PTO, RTT variance, exact native timer deadlines and the `Discarded` event are not
exposed by the pinned iroh public path API. Export `pto_evidence=not_observed`;
never infer a 3900 ms PTO or packet spacing from these coarse counters. Real
milestone spacing can bound when loss and a retransmission first became visible.
Noq's public SendStream flush is a no-op, finish submits FIN, and affinity/priority
only affect pending/future data; they do not declare existing in-flight packets
lost. Locked Noq source keeps the old sent-packet state after abandonment and
requeues its STREAM ranges through native loss handling during discard. This
observation commit changes none of that upstream behavior or its drain/PTO/
congestion logic. External upstream-draft validation remains independent.
