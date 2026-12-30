# G1 ACK source snapshot — independent first slice

Base: `2dcbc065c` (strict G1 evidence parser), Noq-proto 1.7.0 plus the existing
reviewed #770 backport. This is local diagnostic metadata, not a speed selector,
recovery change, or full G1 acceptance. No default, transport, path count, packet,
ACK schedule, authorization, cryptography, deadline or advisory policy changes.

## Exact source of the observation

`AckRttSample` is an optional PathStats snapshot with connection/path-scoped
monotonic sequence, native path generation, actual sampled packet send time,
ACK-processing time and this observation's ACK-delay-corrected RTT. The value is
produced only at the existing `inner_on_ack_received` RTT-estimator update point,
for post-handshake Data ACK processing when the sampled largest packet's retained
record exists and belongs to the current native path generation. The source is
captured before ACK processing removes packet records. Initial/handshake and
inferred acknowledgements do not produce it. A reclaimed largest record, old
path generation or duplicate ACK cannot manufacture a new source. The existing
RTT update and ACK/protocol handling remain unchanged even when no diagnostic
snapshot can be safely supplied.

The RTT estimator returns the exact adjusted observation it already used in its
existing calculation, including the original first-sample rule; no new formula
or estimator state is introduced. The getter filters snapshots from replaced
native path generations. Repeated reads never change sequence/time, and global
ConnectionStats deliberately does not aggregate these path-local observations.
The sequence stops publishing on overflow instead of wrapping and aliasing old
evidence. Storage is one optional snapshot per existing path, constant work per
qualifying sample; no array, history, timer, task or network request is added.
Actual native memory/CPU costs still need external measurement.

A consumer must namespace the source by its actual connection identity and
PathId/generation. A sequence delta is **not** a count of post-decision round
trips: each separately observed sample must still have its own `sent_at` after
the decision. This patch retains only the latest observation, not missing sample
history. It does not implement representative-copy selection, quality expiry,
continuous actor reevaluation or the historical two-fresh-sample confirmation.
Application completion time and cumulative ACK/frame statistics are not sources.

## Functional controls (not executed locally)

The six tests live under `tests::ack_source::`:

- `a_real_ack_records_a_source_without_application_timing`: actual Pair handshake,
  PING transmission and peer ACK, with no application latency inference.
- `an_initial_estimate_change_is_not_a_fresh_ack_source`.
- `a_delayed_stats_read_does_not_make_an_old_ack_source_new`.
- `a_backlogged_ack_keeps_the_actual_predecision_send_time`.
- `an_expired_source_is_not_refreshed_by_a_stats_read`.
- `a_replaced_generation_cannot_borrow_its_predecessors_source`.

The five source negatives start from a real established Pair and transmitted
PING; a test-only state helper supplies an explicit legal ACK using its actual
retained packet number/generation/send time. They are local state controls, not
wire authentication tests. Each sampled case also rejects duplicate-source
creation by repeating the legal ACK. The replacement control models the native
PathData migration constructor and checks that the old generation is absent from
the getter; it does not pretend to validate a future representative selector.
Expiry is visibly old source metadata, not an implemented quality-window policy.

External commands (same reviewed source; require exactly six new source tests):

```sh
cargo test --offline --locked --manifest-path vendor/noq-proto/Cargo.toml --no-default-features --features platform-verifier,ring,ring-ml-kem,rustls --lib tests::ack_source:: -- --nocapture
cargo test --offline --locked --manifest-path vendor/noq-proto/Cargo.toml --no-default-features --features platform-verifier,ring,ring-ml-kem,rustls --lib abandoned_path_ -- --nocapture
cargo test --offline --locked --manifest-path vendor/noq-proto/Cargo.toml --no-default-features --features platform-verifier,ring,ring-ml-kem,rustls --lib multipath -- --nocapture
```

Keep existing native platform, recovery, permission, G1 slow/fast, vendor policy,
real registry advisory and test-only advisory-refusal controls mandatory. This
slice supplies no performance-green or native functional claim before those runs.

## Independent reversible provenance

Published archive remains SHA256
`554fa94a7dd9ef63d7b2dbf7d851466945d4ee6a0f76f512dba1f3a406d2a872`.
The original #770 `backport.patch` is byte-for-byte unchanged. `source.patch`
applies **after** it; both are listed, in order, in the existing Noq vendor review.
`provenance.json` freezes the exact prior #770 complete file set, prior review
hash, original patch hash, new patch hash and original registry source/checksum.
The registry advisory mirror, both Cargo.lock files, features, roles, licenses,
source-registration index and cargo-deny configuration are unchanged.

Only seven vendor files change: connection/mod.rs, paths.rs, stats.rs, lib.rs,
tests/mod.rs and two independent test source files. No crypto or wire-format
file changes. Removing only this patch reconstructs the exact preexisting #770
snapshot; removing both patches in reverse order reconstructs the existing
complete published archive manifest. Reapply checks restore the exact current
reviewed file set. No hash is refreshed without that exact decomposition.

```sh
python3 -B -S tools/architecture/tests/g1_ack_source_test.py
```

Local source-only checks: the original source manifest first rejected the new
unreviewed bytes (RED); after registering the separate reversible layer, complete
source maps and registry reconstruction passed (GREEN). Three independent
provenance tests also reject reordered patches, changed original/new patch
hashes, changed registry checksum, extra source scope and modified source bytes.
Rustfmt checks passed. No Cargo, Rust compilation or network experiment ran on
the source-only Mac. Functional red/green remains external review work.

This local metadata extension is not represented as upstream #770 code. Remove
or revise it only with an independently reviewed upstream source and equivalent
source/negative controls; do not combine its promotion with a default selector
change. The historical G1 ACK provenance and stability requirements remain open
until their later consumer and native validation stages are complete.
