# G1 measured-speed opt-in: first testable candidate

Base `35b02bb46`, whose source checks, two real ACK observation controls, six
source tests, two signal controls and full Noq library passed independently on
Turing. This candidate connects those real sources to an explicit speed policy.
It is a passive, refusal-safe first candidate, not default/release approval, and
has not been compiled locally. Atomic generation-checked role commit is not yet
available in the existing Noq wrapper: this SHA deliberately refuses the final
commit and does not change even opt-in selection. It records
`atomic_commit_available:false`. The next independently reviewed primitive must
compare both native generations and update both roles under the same lock before
this policy is allowed to move a path.

## Scope and unchanged boundaries

Ordinary profiles and the ordinary native selector remain unchanged. The new
`NetworkConfig::with_native_ack_speed_optimization()` is an explicit Rust API
under the existing carrier feature and accepts only an already allowed NativeAuto
policy. It changes no allowed Relay, origin, credential, identity, discovery,
authorization or wire format. Configuration/instance matching includes the new
flag so an old endpoint owner cannot be relabeled as a measured policy.

The first slice deliberately optimizes only **one original native connection**.
Multiple connections, an active G2 recovery or preparation make it defer. It
never creates a new endpoint, opens/closes a path, redials, sends PING/probes or
replays an application request. The intended validated move is limited to existing Available/Backup roles on the
original connection. This passive SHA instead refuses that final write because
separate getter/setter locks cannot protect a same-PathId generation change. Normal QUIC status/ACK/retransmission effects
of an actual move still belong in the packet-cost comparison; no claim is made
that unchanged explicit PING count implies unchanged total packets or energy.
Ordinary initial native IP/Relay startup is retained; after both validated routes
exist and the initial native IP has won, the new quality gates are evaluated as prospective decisions. Native selection
continues unchanged until the atomic commit primitive is installed.

## Gates from the fixed historical protocol

All measurements are genuine source snapshots, not EWMA changes, frame counters,
application latency or reconstructed ACK arrays. Each connection/path/generation
keeps at most eight actual observations in two seconds. The representative for a
road is the copy with most recent observations, freshest on a tie; quality is
that same copy's median. Initial estimates and expired sources are ineligible.
The metadata history has a fixed 128-source cap (16 observer registrations × the
existing native eight-path limit), with no native quota increase.

Eligibility requires a 5ms absolute measured gain, or 10ms within sixty seconds
of a prior move, matching `609cf5c1c:crates/net/src/carry.rs`. Normal confirmation
keeps the two-second floor, both exact sources' two separate post-decision sends,
nonoverlapping post-decision ranges and the same absolute gain. Four seconds
expires the decision; the same target rests thirty seconds. A new source or
representative restarts confirmation. No historical fast branch is used to
pretend that one sample satisfies this candidate's explicit double-fresh gate.

Source-driven observation remains bounded. A pending decision additionally arms
only its finite two/four-second confirmation boundaries, as in the historical
Moving deadline; the timer cannot invent samples. There is no idle periodic
optimization poll or rest-period timer. Closing/replacing the original connection
or losing its source clears the decision; fault recovery retains its own original
budgets and remains separate from this quality optimization.

## Exact A/B commands

Build the **same candidate network test executable** with the existing carrier
feature. Supply the same owned UDP gate used in the original G1 fixture. On the
ordinary Linux test account, run these sequentially, each with a new private root:

```sh
python3 -B -S tests/network/g1_native.py --case slow-direct --policy baseline --network-test-bin /absolute/network-test-binary --gate /absolute/udp-gate.so --root /new/private/g1-baseline-slow-1
python3 -B -S tests/network/g1_native.py --case slow-direct --policy ack-measured --network-test-bin /absolute/network-test-binary --gate /absolute/udp-gate.so --root /new/private/g1-measured-slow-1
python3 -B -S tests/network/g1_native.py --case fast-direct --policy baseline --network-test-bin /absolute/network-test-binary --gate /absolute/udp-gate.so --root /new/private/g1-baseline-fast-1
python3 -B -S tests/network/g1_native.py --case fast-direct --policy ack-measured --network-test-bin /absolute/network-test-binary --gate /absolute/udp-gate.so --root /new/private/g1-measured-fast-1
```

Repeat all four sequentially three times, with new roots. The original exact Rust
name, network topology, calibration, ten-second preparation, fifteen-second
convergence, thirty requests/200ms, zero errors, p95<200ms and both-endpoint final
selection gates are unchanged. Payloads remain unique on the same connection.
The requested policy is bound to the strict proof; actual native observer
registration is checked before measurement. Source diagnostics record each real
sample's sequence/generation, actual send/ACK age and sample RTT, distinct from
business completion time. Public records contain no raw peer/address/credential.

No result is promised in advance: without extra packets an unused backup may
only receive an existing native keepalive every five seconds. That cannot be
reinterpreted as two genuine round trips in a two-second window. Insufficient
backup sources therefore remain a real product red, not a relaxed gate or an
expected-failure pass. The initial retained baseline is slow Direct about 300ms
versus Relay about 80ms: three p95 values 302875/302287/302315µs and convergence
over fifteen seconds; fast Direct passed at 2303/2072/1906µs.

## p7 and further validation

The current A/B is static G1 geometry, not Strict NAT/full p6 or p7 acceptance.
The unchanged historical p7 requires actual Relay at preparation, ten-second
warmup, 300ms Direct restoring to LAN, interactive phases 0/2/4s with both ends
Direct within ten seconds and no request failures, idle phases 0/5/10/14s within
twenty seconds, at most 45s observation, three sequential rounds/21 cases. Those
topology/phase/time gates are not replaced by the finite confirmation timers.
Passive spare-source availability, particularly while idle, remains a real
limitation until measured. No periodic probe is silently added to make p7 green.

Root workspace controls (same carrier build):

```sh
cargo test --offline --locked -p khor-network --features carrier --lib ack_speed_mode_tests -- --nocapture
cargo test --offline --locked -p khor-network --features carrier --lib p2p::recovery_tests::ack_observation:: -- --nocapture
```

New vendor unit controls cover slow Direct/fast Relay with both fresh sources,
fast Direct, sequence jumps/duplicates, post-decision overlap, source replacement
and expiry without idle polling. Vendor standalone execution must resolve the
same reviewed Noq source in an isolated test manifest; it must not rewrite the
reviewed lockfiles. Retain all source, G2 lifecycle, permissions, #770 and cost
controls. No Rust or real network execution occurred on the source-only Mac.

## Source chain

`iroh-optimization.patch` is a separate layer above the exact reviewed observation
baseline; its proof freezes all prior patch bytes, before/after complete file
sets, registry/role/license policy, Noq review bytes and both lockfiles. This
slice changes **no Noq source or Noq review**. Only the five named iroh files
change; project mode/fixture/parser changes are outside that vendor patch.

```sh
python3 -B -S tools/architecture/tests/g1_ack_optimization_test.py
python3 -B -S tests/network/g1_native_test.py
```

Three source controls and seven parser controls pass locally; Rustfmt/diff checks
pass. Existing earlier-layer tests still require the separately coordinated
ordered-peel adaptation before a combined integration can be green. G3's original
pending-source evidence/history must be preserved during the explicit ordered
union; never copy this candidate's iroh vendor map over another branch's layer.
