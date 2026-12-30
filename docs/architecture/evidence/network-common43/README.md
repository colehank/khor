# Common Network runtime preparation, local review 43

Base `6457d8a56` already contains the passive `b223fc153` source slice on
`49b44a31c`, including #169..171 and the approved zbus lock. This independent
branch integrates only common history through `dc5823f51`; no later G1/G3
policy activation, return-leg implementation or recovery authority is imported.
No push, merge, local Cargo/build or runtime acceptance is performed here.

## Slice 1: optional observation and nonwrapping identity

The exact runtime source delta `b223fc153..35b02bb46` imports the observer
from `27bbc6bd0` plus its nonwrapping ID correction `35b02bb46`. New genuine
ACK callbacks remain opt-in: the existing default selector returns no observer
registry and enables no new wake/timer/path decision. It changes no endpoint
identity, authorization, routing permission, transport crypto configuration or
application retry. The new network test module is registered additively;
existing dual_pool/G6 and host/terminal/mobile/coexistence sources stay intact.
No G1 native comparison fixture or later G1/G3 path is transplanted.

Historical `g1-observation38` evidence is imported byte-for-byte from
`35b02bb46`. Existing `noq770/vendor.json`, `p24/iroh-vendor.json`, old patches,
old provenance and `vendor_policy.py` are preserved. Active review records are
new `network-common43/{noq-proto,iroh}-observer.json` files, selected by the
vendor review index. Their complete current file maps, upstream baselines,
patch order, original registry checksums, licenses, audit features and allowed
workspace roles remain covered by the original policy/reconstruction checks.
New source and index records require independent review; local source checks
do not replace that audit.

`network_common_layers.py` creates a temporary exact historical source view
by peeling only registered common tails, then replays every peeled patch and
requires the actual complete current tree. Unknown tails, order, source scope,
roles, registry metadata, prior/new patch bytes and current source changes
still fail. Original source tests retain their assertions and negative controls;
the adapter never points them at an unrelated old checkout.

## Independent lock increment

`zbus-lock.patch` is the exact `589e6444f..49b44a31c` Cargo.lock maintenance
increment. It is not applied to the worktree during source tests. The additive
`layers.json` registers its immutable patch hash and exact before/after lock
hashes. Offline controls reverse it only in a temporary copy and require the
original historical whole-lock hash. At slice 1 the actual root lock remains
`ad20b489269f1d0bf1c80ce88a616e6d6fd12f79879d6b97e7fc6246d0207478`.
The permitted changed package set is exactly the zbus/macros/utils/runtime/
zocket chain plus required zoter dependency disambiguation; unrelated records
or lock metadata cannot be hidden by this increment. A supplied modified proof
cannot substitute the current hash for its historical expected hash.

Old expected lock/source hashes are not edited, ignored or refreshed. Conditional Noq vendoring requires its own separately reversible source,
root-manifest/root-lock and unpatched audit-mirror increments before landing.
Slice 3 below records those independent increments; they do not piggyback on
this zbus layer.

## Per-slice checks and required real validation

Source-only checks completed for slice 1: three original ACK-source controls,
three observer controls and three additive layer controls (9/9). All use only
Python, filesystem hashing and bounded git-apply reconstruction, no Cargo or
network access. Protected-file hashes include the original terminal regression,
dual_pool, coexistence controls, old vendor ledgers and policy implementation.

Authorized build-host commands (not executed locally):

```sh
python3 -B tools/architecture/tests/g1_ack_source_test.py
python3 -B tools/architecture/tests/g1_ack_observation_test.py
python3 -B tools/architecture/tests/network_common_layers_test.py
cargo test --locked -p khor-network --features p2p,carrier ack_observation
cargo test --locked --manifest-path vendor/noq-proto/Cargo.toml ack_source
cargo test --locked --manifest-path vendor/noq-proto/Cargo.toml ack_observer
cargo test --locked -p khor-host --features p2p --test peer
cargo arch
python3 tools/architecture/vendor_policy.py --deny /explicit/fixed/cargo-deny --offline-advisories
```

Run the existing complete product and unpatched upstream advisory workflow,
archive checks and negative advisories, using unchanged deny policy. Compare
actual frozen binary hashes and rerun the established Network/terminal/G6/G8
regressions before integration. Neither source reconstruction nor a unit-test
pass establishes real transport recovery or combined G1/G3 behavior.

## Slice 2: passive optimizer and explicit opt-in configuration

The exact runtime source delta `35b02bb46..8bbf99346` adds passive ACK
selection and explicit `NativeAuto` optimizer configuration. The default is
false and `commits_enabled()` remains false: neither path authority nor a
native runtime move is enabled. No subsequent G1/G3 guard or activation is
imported. Only the five proven Iroh source paths plus the existing Network
configuration builder are changed. Historical `g1-optimization38` bytes remain
unchanged; its active ledger is the new `iroh-optimization.json`. The historical
Noq ledger is checked as an exact reconstructed predecessor of the complete
current tree, through a separately hashed additive snapshot.

Pure source checks now include all three optimizer controls and a negative
for an unknown or forged historical ledger. Required build-host additions:

```sh
python3 -B tools/architecture/tests/g1_ack_optimization_test.py
cargo test --locked -p khor-network --features p2p,carrier
cargo test --locked --manifest-path vendor/iroh/Cargo.toml ack_optimization
```

These commands supplement slice 1 and full vendor/advisory checks; they do not
claim transport acceptance. This slice leaves both Cargo locks unchanged.

## Slice 3: conditional primitive, published Noq wrapper, commits disabled

The exact `8bbf99346..dc5823f51` vendor delta is imported, including the repaired
real two-route proto fixture from `dc5823f51`. This adds atomic comparison of
native generations, observation registration/sequences, roles and lease under
the existing connection lock. Rejection changes neither role nor pending
frames. The wrapper is published Noq 1.7.0 plus its original separate whitespace
and two-file functional patches. `commits_enabled()` still returns false. No
later receive-path authority, G1/G3 activation, policy, demand or retry is
imported. The G1-native-specific fixture/registration is left on its dedicated
branch; no existing test is removed. The seven proto positive/negative controls
and original optimizer controls are included in their original vendor modules.

New audit scope is the published 34-file Noq baseline, its wrapper/whitespace
patches, conditional proto/Iroh source layers, active ledger records,
root patch/exclude and source-only lock transition, and the unpatched audit
mirror's explicit Noq dependency. Historical `g1-conditional38` evidence is
byte-for-byte; old ledgers and expected proof hashes remain unchanged. New
active proto/Iroh ledgers live in this directory. All current vendor source
maps and full upstream reconstruction are checked by the unchanged policy.
No advisory exception or version change is introduced.

`noq-root-lock.patch` removes exactly the Noq 1.7.0 registry source/checksum,
keeping every other package/feature dependency unchanged. `noq-audit-lock.patch`
adds only the audit root's direct Noq dependency, retaining the registry source
and checksum. These are distinct reversible layers from zbus: the registry
records both orderings of the independent root-lock increments. Controls
reconstruct exact historical locks and reject tampering of either current
lock; no historical hash is replaced with the current one. The current root
lock therefore intentionally differs from both the old evidence and #175:
`b5cc0e9a46fb659f4f4e439dbe26c090a556d6833df02993740cb9243d6d525e`.
The current audit lock is the original conditional hash
`eaff8e5c774db8e77f99ad0f5ed9ca2e50857f7a998724cf275b3ba90edfed86`.

Build-host validation in addition to prior slices (not run locally):

```sh
python3 -B tools/architecture/tests/g1_ack_conditional_test.py
python3 -B tools/architecture/tests/network_common_layers_test.py
cargo metadata --locked --format-version 1 --no-deps
cargo metadata --locked --manifest-path tools/architecture/upstream-audit/Cargo.toml --format-version 1 --no-deps
cargo test --locked --manifest-path vendor/noq-proto/Cargo.toml --lib --no-default-features --features platform-verifier,ring,ring-ml-kem,rustls tests::path_move::
cargo test --locked -p khor-network --features p2p,carrier
cargo test --locked -p khor-host --features p2p --test peer
cargo arch
python3 tools/architecture/vendor_policy.py --deny /explicit/fixed/cargo-deny --offline-advisories
```

Standalone Iroh tests must use explicit absolute patch paths for this tree's
Noq/proto; see the preserved conditional README for the exact command. Excluded
vendor locks are historical upstream artifacts; do not silently relock them.
Use the established same-source library harness if standalone locked resolution
requires a separately reviewed lock. Inspect resolved product runtime features
and unpatched mirror features, archive checksums, all original advisory negatives
and the full rebuild suite before integration. Source checks (12 original plus
5 integration controls) pass locally, without Cargo. No live runtime or G1/G3
combined-path acceptance is claimed.
