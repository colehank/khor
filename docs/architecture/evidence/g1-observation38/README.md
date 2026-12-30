# Independent opt-in ACK observation, second slice

Base: `b223fc153`. The first ACK-source slice's five fields and their genuine
RTT source point are retained. This slice adds local observation identity,
two-source post-decision provenance checks and sample-driven bounded wakes.
It does not install a speed policy or promote paths. Default selectors return
no registry and retain the original native scheduling and selection.

## Wake path and bounds

A custom selector explicitly returns a stable, endpoint-owned
`AckObservationRegistry`. Builder passes that optional factory through the
existing transport config. The factory allocates one registration only during
native connection setup. No new dependency or process-global state is used.
The producer's fixed slot is an AtomicBool plus executor Waker. Genuine source
publication changes false→true and schedules at most one wake while pending.
The concrete iroh waker only calls Tokio Notify::notify_one: no observer/user
callback, application lock, I/O or allocation runs in ACK processing. Registry
locks occur only during setup, binding and disposal. Raw local pointer/scope
and connection tokens are omitted from Debug output and never enter the wire.
The generic Noq factory contract requires a scheduler waker, never inline work.

Each actor has at most sixteen observer registrations, sixteen waiting futures,
sixteen queued source IDs and one 250ms batch deadline. These are observer-only
resource caps, not transport quotas or a change to any old latency gate. Capacity
exhaustion retires observation and preserves the data connection. The batch reads
only its bounded queued sources, not every connection, and reuses its queue
storage. Default actors allocate no observer queue/future set, have no sample
timer and install no producer factory. Each opted-in native connection has one
slot; there are no per-path tasks or per-request owners.

The consumer clears pending **before** reading snapshots, so an ACK racing the
read leaves a subsequent wake. It accepts only a new genuine source sequence,
never a timer tick or an obsolete notification. No ACK means no newly scheduled
timer; there is no periodic observer poll. Connection-close handling has higher
priority than the new wake branch. Registration/source IDs are checked again at
consumption, retired signals cannot be re-enabled, weak entries disappear at
disposal, and ID exhaustion fails closed for observation only.

The callback is `PathSelector::observe_ack_samples(ctx)`, with a default empty
implementation. Its return value cannot change selection: ACK batching never
calls select_path/apply_selected_path or opens/closes a path. Native select()
retains its existing topology-event callers. A later reviewed promotion slice
must explicitly connect its speed/gain/lifecycle rules; an observation callback
is not a hidden RTT-only selection strategy. No new packets or business requests
are emitted by the observation machinery.

## Identity and freshness

`PathSelectionData::ack_observation()` returns opaque endpoint-local factory
scope, registration, live connection, PathId and native path generation with a
verbatim copy of the genuine Noq source snapshot. Actor reads bracket tuple lookup
with same-generation snapshots; a changed tuple is excluded until normal native
topology handling confirms it. It never tags a new generation with an old cached
tuple. Only an actor-confirmed generation from an enabled registration is exposed.
Abandoned/closed paths and closed connections are excluded. Lagged topology
events retire that observation subscription and clear its proof, without guessing
topology or changing the authenticated data connection. No new PathEvent crosses
the registry noq wrapper, which correctly ignores unknown variants.

`FreshAckPair` is a bounded provenance helper, not a quality selector: at most
eight actual observations per bound source over two seconds, the historical
two-second normal confirmation floor and four-second episode expiry. Each side
must supply two separately observed, monotonically sequenced samples whose
actual packet send time is after the decision. Duplicate batches, sequence jumps,
old-send ACKs, late reads, invalid clock ordering, initial estimates and wrong
connection/path/generation sources cannot manufacture rounds. A sequence delta
is not a fresh-round count. No RTT-array reconstruction or application duration
is used. `ready_for` additionally requires both current live source identities;
`ready` alone proves neither authorization nor that an owner remains live.
The later policy still owes representative-copy choice, variation/gain checks,
fault policy, p2/p6/p7 topology and native cost validation.

The five first-slice fields, G3 pending ACK/PTO observations, encryption,
authorization, recovery deadlines and native quotas are not reimplemented here.
A stopped observer does not stop recording first-slice diagnostic snapshots;
it only removes the optional consumer's ability to treat a retired subscription
as current provenance.

## Source-first tests and external execution

No Rust compilation or network experiment ran on the source-only Mac.
Two root-workspace native tests, gated by the existing explicit `carrier`
feature (which already enables unstable custom selectors), use only configured loopback IP, disabled Relay
and cleared lookup. They use the same authenticated original connection for ten
unique payload/reply operations, verify both identities and stable connection,
and stop owned tasks/endpoints on failure. The opt-in case requires real ACKs to
reach the observation callback and validates two real source histories; the
default-off case requires zero callbacks/observations. Both require no continuing
callback activity during silence. Negative checks reject replayed samples,
pre-decision source times, wrong generation, absent live owners and expired
confirmation. They do not claim a complete two-candidate G1 speed comparison.

```sh
cargo test --offline --locked -p khor-network --features carrier --lib p2p::recovery_tests::ack_observation:: -- --nocapture
cargo test --offline --locked --manifest-path vendor/noq-proto/Cargo.toml --no-default-features --features platform-verifier,ring,ring-ml-kem,rustls --lib connection::ack_observer::tests:: -- --nocapture
cargo test --offline --locked --manifest-path vendor/noq-proto/Cargo.toml --no-default-features --features platform-verifier,ring,ring-ml-kem,rustls --lib tests::ack_source:: -- --nocapture
```

Expect respectively two native workspace tests, two signal unit controls and the
unchanged six first-slice source controls. The additional iroh module unit tests
cover source/window rules, retired binding, wrong scope and local ID exhaustion;
standalone vendor tests require the reviewer to resolve their isolated manifest
against this same patched Noq source, without rewriting reviewed lockfiles.
Retain G2 close/replacement/late-owner, permissions, #770 multipath and current
slow-Direct/fast-Relay versus fast-Direct observations. This slice cannot turn
the retained slow-Direct product red into a speed-policy green.

## Independent reversible layers and integration

`noq-observer.patch` and `iroh-observation.patch` are independent zero-context
patches. Each proof entry freezes the complete b223 file set, prior patch hashes,
original registry source/checksum, policy/roles/features/license, new patch hash
and resulting complete file set. Both Cargo.lock files and old patches are
unchanged. Each new patch peels to its exact b223 baseline and reapplies exactly;
the full existing patch chain still reverses to the exact published manifest.

```sh
python3 -B -S tools/architecture/tests/g1_ack_observation_test.py
```

Three standalone source controls pass, including reversed-layer reconstruction,
forward reapplication and unknown-tail/hash/scope/policy/lock negatives. Rustfmt
and diff checks pass. The old `g1_ack_source_test.py` still explicitly assumes
exactly two Noq layers and tries reversing its own patch without peeling this
new layer; two of its tests correctly reject this additional layer. Its ordered
peel update belongs to the separately coordinated source-gate task, not an
exception or skip added here. That integration blocker remains visible.

G3 `e9592ae46` has its own pending-ACK layer based on b223. This candidate does
not contain or overwrite that layer. Integration must choose an explicit ordered
union baseline and preserve **both** original reverse proofs/history. Do not copy
this candidate's vendor.json over G3's file map: compose the exact patch chain,
reconstruct the combined bytes and review the new complete hashes. If adjacent
source hunks prevent an exact inverse, rebase one independent layer and record
its new baseline/patch proof rather than relaxing source checks.

The initial external `27bbc6bd0` source gates passed, but its library build was
blocked by ten missing public API documentation errors in the new iroh module.
The follow-up supplies all ten API docs and the five new Noq observer API docs,
without suppressing or changing lint levels. Its setup-only local ID allocation
uses compare_exchange_weak instead of deprecated fetch_update while preserving
nonwrapping IDs and the crates' existing minimum Rust compatibility. The retained
log is `resume-0431/ack39a/priv04/ack38/ack39a/flow.log`; this preparation failure
is not a native functional result. Existing cryptographic-source deprecation
warnings are unchanged and outside this metadata slice.
