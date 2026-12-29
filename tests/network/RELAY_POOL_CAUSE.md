# Native Relay recovery gates and investigation

This document separates a repeatable **positive native gate**, the complete
historical investigation, and the real PTY business gate. A native echo is not a
terminal receipt, one PTY effect, authorization or a permission-revocation proof.
The product opt-in is only the explicit V1 two-to-four-source owned Relay pool;
force, disabled, public/default and legacy behavior remains unchanged.

## Passing G4's implemented local pool slice

Require all of these independent results from the exact reviewed build:

1. The fixed four-case positive native gate below: actual bidirectional original
   Read, one dispatch, original connection retained, exercised guarded recovery,
   healthy/default controls and cleanup. No merely connected home or successful
   prepare counts as a business reply.
2. The non-ignored map-size rejection test: opt-in maps of zero/one/five sources
   refuse before connecting to any of five owned receivers.
3. `tests/network/relay_pool.py`: the real authenticated original PTY/Shell, one
   Input effect and original receipt, automatic selected-Relay loss followed by
   one original Read within its unchanged five seconds, original receipt after
   loss, revocation refusal, no forbidden receiver/redirect/port80 access, per
   source credentials, disabled no-credential/no-network behavior and cleanup.
   Keep its existing three independent rounds; do not replace it with raw echo.
4. The existing network policy/unit/format/lint and vendor source/audit gates.
   No zero-match or ignored-only run is an executed control.

The independent executor reported `pool27b` at `ffbccd57a` passed the real PTY
three times. It also reported both raw guarded controls at `ac87405ea` accepted
the native guard and dispatched once, with historical red comparisons retained.
These are supplied execution results, not local Mac execution claims. Preserve
source/lock/binary identities and all private raw evidence alongside results.
The new report fields and fixed collector selection still require independent
execution; their local checks use only Python synthetic controls.

## Execute the fixed positive native gate

On the independent Linux build executor (never build/run Rust on MacLab):

```sh
cargo test --locked --offline --features peer-relay -p khor-network --test relay_pool_cause --no-run
python3 -B tests/network/relay_pool_cause.py --suite positive --test-bin EXACT_BUILT_TEST_EXECUTABLE --root NEW_PRIVATE_POSITIVE_ROOT
cargo test --locked --offline --features peer-relay -p khor-network --test relay_pool_cause pool_optin_refuses_non_pool_maps_before_connecting -- --exact
```

`--suite positive` is an explicit fixed selection of four already existing tests:
`known_home_guarded_original_connection`,
`automatic_guarded_original_connection`,
`healthy_optin_pool_keeps_original_connection`, and
`healthy_default_single_keeps_original_connection`. No arbitrary include/exclude
filter exists. It requires exactly one validated record and actual zero exit
per test. Both guarded cases must actually record a successful preparation,
400 ms quiet observation and accepted full native path report; an unexercised
guard is not a passing guard control. It checks original owner/connection/open
target, one target dispatch, real reply before the original five-second deadline,
and clean teardown. The automatic control must have no explicit withdrawal.
Healthy cases must exercise expired/wrong-peer preparation rejection.

The machine-readable result retains actual return codes even when evidence
validation fails, plus fixed `collection_failure` categories. Per-case
`elapsed_ms` and `total_elapsed_ms` use local monotonic elapsed time; each test
retains the existing 45-second outer collection watchdog and original five-second
business budget. `positive_evidence` explicitly marks PTY receipt/effect
`not_exercised`. Native pass is only this slice, not all G4 or a public-network
availability claim.

## Preserve the full investigation, including real red

The default command remains the full ten-case investigation:

```sh
python3 -B tests/network/relay_pool_cause.py --suite investigation --test-bin EXACT_BUILT_TEST_EXECUTABLE --root NEW_PRIVATE_INVESTIGATION_ROOT
```

It preserves every actual status and returns nonzero if any comparison is red.
Expected historical red is never inverted, retried into green or silently omitted.
A positive-suite pass does not imply this investigation is all green.

| Existing exact test | Capability / causal choice | Preserved observed result |
| --- | --- | --- |
| `automatic_pool_home_loss` | Default native behavior; no withdrawal | Red |
| `explicit_withdrawal_after_home_loss` | Default; explicitly withdraw failed source | Red |
| `known_home_original_connection` | Default; both new homes connected, original connection | Red |
| `known_home_parallel_fresh_dial` | Default; same Endpoint dial while old QUIC remains open | Red |
| `known_home_closed_connection_redial` | Default; close only failed old QUIC, same Endpoint dial | Green; causal comparison only |
| `known_home_prepared_original_connection` | Opt-in; prepare before Read; keep original QUIC | Red; one-way dispatch is not reply |
| `known_home_guarded_original_connection` | Opt-in; withdrawal cause control, pending Read then prepare/report | Green |
| `automatic_guarded_original_connection` | Opt-in; no withdrawal, pending Read then prepare/report | Green |
| `healthy_optin_pool_keeps_original_connection` | Healthy opt-in pool; expired/wrong-peer rejection | Green |
| `healthy_default_single_keeps_original_connection` | Healthy default single entry, capability off | Green |

Explicit withdrawal and failed-old-QUIC close are cause controls only. Neither
is substituted for automatic recovery or used to claim production repair.

## Why these controls exist

The early `pool23pass`/`pool24tr` real PTY failures exhausted the original five
seconds after actual selected Relay loss. The old native actor's ordinary report
period was 20–26 seconds; historical H I51 requested a non-major full report on
same-URL Connected-to-non-Connected transitions. A fake `network_change()` would
also rebind/notify QUIC and is not used. Report acceleration alone failed:
`cause25b` had both new homes connected in about 520/537 ms but no original
request dispatch before the deadline.

Native known candidates are not actual opened paths. The old candidate logic
handled IP/Relay alternatives, not different Relay/Relay alternatives. Parallel
fresh dialing also remained stale while the old connection lived; closing that
last old connection allowed a same-Endpoint dial. The controlled opt-in native
adaptation therefore requests bounded reports and prepares only different known,
still-approved Relay paths for the same peer/allocation/recovery generation and
deadline. It never closes the original QUIC connection. Its ordered patches,
actual hashes and official reverse-source checks remain in the registered vendor
policy; no pin/license/audit threshold is changed.

`g4mut26` then proved prepare=true and one target dispatch were insufficient:
the reply did not return on the old connection. The retained prepare-only red
records that fact. The two guarded controls instead submit one Read first,
observe for 250 ms, prepare under the remaining budget, require a genuine
400 ms unchanged old-carrier UDP receive interval and invoke the public native
report with the pre-Read STREAM count and original path/weak allocation. Every
step consumes the same five seconds. The original pending Read wins if it
replies, but a skipped guard is not positive guard-gate evidence. They never
repeat its body, create another Endpoint or close the QUIC connection.

`pool26a` real PTY failures additionally exposed an application eligibility
blocker: `Recovery::probe` accepted only IP route hints, while an explicit pool
admits only `Address::NativeAuto`. The pool-only repair uses approved hints for
the original peer on the original Endpoint, retaining the semaphore/lock/closed
checks, ALPN, permissions, fresh/silent/unavailable distinctions, quiet activity
counters and full native report. It sends no business payload. This was the
specific repair independently followed by `pool27b`'s real PTY 3/3.

## Evidence and remaining scope

Native records have at most 128 fixed-enum events on one monotonic clock: actual
home/registration/report observations, known versus opened paths, original
open/write/read/dispatch, prepare/report, and cleanup. Source indices are only
0/1; counts are at most eight. URLs, IDs, addresses, bytes and peer reasons are
excluded. Private stdout/stderr stay under a new owner-only root. A missing
record is unknown/collection failure. Real PTY reports separately retain bounded
failure/cleanup-ingestion evidence, original receipt/effect flags, elapsed times
and child/fixture cleanup confirmation; see `INFRASTRUCTURE.md`.

The real fixtures cover two owned loopback HTTP Relays with native peer TLS,
owned stores/processes and suppressed direct UDP. They do not prove three/four
source fault behavior, public Relay operations, WAN latency/partitions, mixed
interfaces, siblings under fault, mobile power, DNS privacy, Pkarr/mDNS/proxy
routing or dynamic configuration revocation. Different custom CA roots remain
rejected because one Endpoint cannot isolate them. Configuration disable means
close/reopen; pairing/resource revocation remains independent.

A public single-Relay NodeID-only `NativeAuto` hint still meets the old probe
ineligibility condition, even if iroh independently learns direct paths. The
pool repair deliberately does not alter it. Healthy single-entry raw native
traffic is covered, but it is not a Khor public-service or failure-recovery test.
This restriction does not prove all native recovery fails: iroh can still handle
its own paths, and no alternate Relay is authorized by a single-source choice.
The next safe step is an independent owned-loopback single-source NativeAuto
application control, contrasting missing-IP and explicit-IP automatic mode,
recording original dispatch/probe/report/receipt behavior under real carrier
loss. Only after that evidence should a separately scoped observation change be
considered; it must not add public discovery, broaden force, enable a pool or
weaken unknown/permission decisions. No public service is contacted here.

Local source-only checks:

```sh
python3 -B tests/network/relay_pool_cause_test.py
python3 -B tests/network/pool_observation_test.py
python3 -B tests/peer-relay/local_trace.py
python3 -B tests/relay/infra_policy_test.py
rustfmt --check --edition 2024 crates/network/tests/relay_pool_cause.rs
```


The independent fixture-only next slice is `SINGLE_RELAY_CAUSE.md`: one owned
Relay with NativeAuto/no IP candidates and a same-Endpoint/same-peer sibling.
Its four-case investigation preserves actual red and is not silently added to,
or substituted for, the fixed four-case pool positive gate.
