# G1 conditional role primitive, commit remains disabled

Base `8bbf99346` remains the separately measurable passive candidate. That
candidate's first same-scenario remote A/B observation was slow Direct
302375/302891 µs p95 (baseline/passive, both fail the original gate), fast Direct
2236/2496 µs (both pass). These are observations from one round, not three-round
acceptance. Full remote result ownership and logs remain with the reviewer.

This increment adds a conditional native primitive but deliberately keeps even
the explicit `ack-measured` configuration’s final role commit disabled. Ordinary NativeAuto, published
versions, permitted origins, authorizations and cryptographic configuration stay
unchanged. There are no probes, new connections, new paths, closes, replayed
requests or ordinary-statistics scans. The original single-connection condition
and G2 recovery/preparation deferral remain enforced.

## Linearization and refusal

The upstream published Noq wrapper only provided separate `Path::set_status`
calls. It could not compare native generations and update both roles under one
connection lock. The new `Connection::move_path_if_current` obtains that existing
lock, then reads `runtime.now()`. Proto validates the original live observation
registration, established multipath connection, two distinct validated,
non-draining native paths, exact generations, exact latest genuine ACK source
sequences and the expected Available/Backup roles. It validates all conditions
before either mutation. Success queues only the two normal native role updates;
rejection changes neither role nor pending role frames, and the wrapper suppresses
the driver wake. No user callback, network I/O or new allocation occurs inside
this primitive. The caller still owns history, stability, receive-path attribution and authority policy;
this local primitive grants no remote permission.

The prepared actor integration continues to require two separately observed genuine post-decision
sends and ACK-processing points per exact source, the original two-second floor,
four-second expiry, stable non-overlapping sample ranges, original 5/10 ms gain
and 30-second same-target rest. Its lease also expires at the older of each
source's latest two qualifying samples plus two seconds. A lock delay cannot
extend this lease. The native primitive conservatively rejects a changed latest
sequence, even if the change might have represented useful new evidence. It
checks actual packet send time rather than initial RTT, counters, arrays or
application duration. The actor holds the original connection handle through
commit, checks both opaque identities against it, and would update its selected-path
watcher only on successful native commit. The early commit-disabled guard remains
until actual ACK receive-path provenance is available. It never calls the general path-opening
or path-closing apply routine for this move.

## Mixed return-leg evidence prevents activation

The reviewer’s three passive rounds found caller Relay sources arriving around
6.05 s / 11.2 s (one round also 6.36 s), server around 1.21 s / 6.05 s / 11.2 s,
with genuine source RTT approximately 191–193 ms. The initial roughly 82 ms
source was already 10.1 s old. These values cannot be treated as new same-path
80 ms Relay evidence. A packet sent over Relay may be acknowledged on the peer’s
slow Direct leg. The current Noq `on_path_ack_received` passes the acknowledged
path ID to `inner_on_ack_received`, but does not carry the actual receive path
into the five-field ACK source. Freshness and exact sequence alone do not close
that attribution gap.

Consequently `commits_enabled()` remains false and the actor rejects before the
new primitive. Existing normal native selection remains effective even in this
explicit experiment. A subsequent independent source layer must capture the
actual authenticated packet’s receive path and native generation, reject a
different return path or generation, and test mixed-leg negatives before any
path-speed decision can commit. It must preserve Noq’s normal RTT estimator and
protocol behavior. The new native primitive’s unit controls test atomic local
role bookkeeping, not bidirectional route quality or policy activation.

A quiet backup may not supply two genuine ACK samples within two seconds. This
increment does not manufacture them, add traffic or relax the gate. Slow Direct
may therefore remain red; an observed speedup is not claimed before the original
A/B gate passes. Neither this isolated loopback case nor policy unit fixtures
claim full historical p6/p7 acceptance.

## Source chain and dependencies

`vendor/noq` is the existing dependency, exact published version 1.7.0, not a new
runtime crate. Original archive SHA256
`89e91d0e85b20fd0d66cada5764e57c072812060005b731d4aa9513a11027753`
was checked against the authorized local cache and independently on Turing.
Only `src/connection.rs` and `src/lib.rs` have functional changes. The published
examples/README.md contains five trailing-space lines rejected by the repository
pre-commit hook. A separate reversible `noq-published-whitespace.patch` removes
only those five line-ending spaces. It is a Git binary patch so its own removed
lines do not repeat the forbidden trailing whitespace; the complete original published hashes are
retained. No hook or whitespace policy is bypassed.
The full 34-file baseline, licenses, review roles, checksum and isolated registry
advisory mirror are recorded in `noq-vendor.json`. Turing independently confirmed
the non-dev runtime feature union is exactly fast-apple-datapath, ring,
ring-ml-kem, runtime-tokio, rustls. Dev-only platform-verifier is excluded from
that runtime feature claim.

The proto and iroh patches are independent ordered increments on the exact full
source maps at `8bbf99346`; earlier #770, ACK, observer and passive patches are
unchanged. Reversing only this increment yields those exact maps. Reversing the
complete named chain yields the exact published source set. G3 is not silently
combined: its pending/source and wrapper-forwarding layers require a separate
explicit ordered union baseline. No vendor policy, cargo-deny, credentials,
workflow, runner labels or frozen CI commands are changed.

The reviewer supplied and independently locked-resolved both lock fragments:
product SHA256 `deb47f7667c52d973567312d639241796557b7f0c7abbde3b7400b6bbe6b2992`
removes only Noq’s registry source/checksum; audit SHA256
`eaff8e5c774db8e77f99ad0f5ed9ca2e50857f7a998724cf275b3ba90edfed86`
adds only `noq` to the audit root dependency list and retains its exact registry
source and checksum. Both were copied only after matching these hashes.

## Validation and exact commands

Local validation is source-only: rustfmt, Python strict provenance controls and
parser controls. Rust tests below require the reviewer-generated locked graph
and remote execution. The genuine fixture establishes two native paths and sends
real PING/ACKs as test setup only. One positive control checks both roles with no
path creation; six negatives cover same-PathId replacement between observation
and commit, lease expiry while waiting, changed latest sequence, changed role,
changed registration and actual observer retirement, preserving roles and pending frames on refusal.

```sh
python3 -B -S tools/architecture/tests/g1_ack_conditional_test.py
python3 -B -S tests/network/g1_native_test.py
cargo test --locked --manifest-path vendor/noq-proto/Cargo.toml --lib --no-default-features --features platform-verifier,ring,ring-ml-kem,rustls tests::path_move::
cargo test --locked --manifest-path vendor/iroh/Cargo.toml --config 'patch.crates-io.noq.path="ABS_VENDOR_NOQ"' --config 'patch.crates-io.noq-proto.path="ABS_VENDOR_NOQ_PROTO"' --lib --no-default-features --features tls-ring-ml-kem,fast-apple-datapath,unstable-net-report,unstable-custom-transports socket::ack_optimization::tests::
```

The standalone iroh command must use absolute paths to this candidate’s vendored
Noq and proto, with its independently generated same-source lock; the product
root patch table is not inherited by an excluded standalone crate. The existing
Turing same-source library harness is also suitable.

Build the same carrier-enabled network test binary for both modes, then repeat
three rounds sequentially with a new evidence directory for every invocation:

```sh
python3 -B -S tests/network/g1_native.py --case slow-direct --policy baseline --network-test-bin ABS_NETWORK_TEST_BIN --gate ABS_GATE --root NEW_EVIDENCE_DIR
python3 -B -S tests/network/g1_native.py --case slow-direct --policy ack-measured --network-test-bin ABS_NETWORK_TEST_BIN --gate ABS_GATE --root NEW_EVIDENCE_DIR
python3 -B -S tests/network/g1_native.py --case fast-direct --policy baseline --network-test-bin ABS_NETWORK_TEST_BIN --gate ABS_GATE --root NEW_EVIDENCE_DIR
python3 -B -S tests/network/g1_native.py --case fast-direct --policy ack-measured --network-test-bin ABS_NETWORK_TEST_BIN --gate ABS_GATE --root NEW_EVIDENCE_DIR
```

The original isolated namespace, independently verified injection, measured
transport legs, ten-second warmup, fifteen-second convergence, thirty unique
paced requests, same connection/identity, zero errors and p95 below 200 ms gates
remain mandatory. `atomic_commit_available:true` reports API availability; it is
not evidence that a move occurred or that the performance gate passed.


## First remote fixture red and isolated repair

The first Turing run of `92d8b62e3` compiled the network/observer controls but
all seven proto conditional controls failed at the required
`sample.sent_at > decision_at` assertion; routing traces reported no route.
The fixture incorrectly supplied one client and two server addresses to
`simple_symmetric`, whose zip silently dropped the second server link. The
isolated repair uses `from_routes` with explicit two-way 0→0 and 1→1 interface
registration, including a distinct second client socket. The fresh-send
assertion remains and an additional per-path strictly newer source-sequence
assertion checks the actual transmitted PING was acknowledged. No old sample is
accepted, no assertion is relaxed, and no local Rust execution is claimed.
