# Bounded original-connection standby and native recovery selection

Turing independently confirmed db731297c: the genuine native empty/send/ACK/FIN
half-lifetime control passed, while both original pruning policy assertions hit
their intended failures. The original real target-family traces and strict
five-second/100-request failure tables remain unchanged. This GREEN is a candidate
until native compilation, controls and those original real gates are rerun.

Active original send halves now protect **at most one** already established,
native-ready opposite-family IP backup on that same connection. A selected Relay
can similarly retain one ready IP. The marker is a single minimum candidate, not
a collection or new allowance per half. Every unmarked redundant IP is still
pruned; same-family candidates gain no extra exemption; idle clients and server
ownership keep their original pruning rules. Native max paths, managed-path cap,
CIDs, validation, idle timers and original recovery/probe limits are unchanged.
An open empty half covers the pre-first-write and between-key intervals without
pretending bytes are in flight. An unused half can retain only that one backup,
not renew its native idle lifetime or trigger packets. Completed FIN, acknowledged
RESET and closed-connection controls distinguish work from idle. Idle pruning is
reevaluated on existing actor events; no immediate stream-close notification or
new timer is claimed. Existing native idle expiry still runs while a half is open.

A new cold native snapshot explicitly distinguishes object identity from readiness:
ready requires an open connection, current object, native validated state,
non-draining/non-abandoned state and existing remote CID. It proves no delivery
or business authorization. Ordinary public final stats remain available exactly
as before, but selector input excludes retired/closed historical stats. This stops
an old low-RTT object from reviving as a selectable route. Actual same-connection
failure recovery now invokes the **existing configured path selector** on only
that original connection's ready paths, excluding its proven bad original tuple;
it no longer chooses an arbitrary HashMap alternative or another connection's
path. Thus native IP-primary/Relay-backup policy and original same-tier bias are
reused rather than replaced with a family priority or new optimizer.

A fresh native Established event may refresh only the current original recovery's
preferred ready path. It rechecks that existing recovery generation and expiry,
never extends the original 15-second recovery, and never changes the peer-global
selection in this helper. Existing original-tuple reprobe/current-probe retirement
logic, at-most-three probe rounds and original scheduling/backoff remain unchanged.
This is not an OS interface-epoch retirement protocol: an old tuple can return
only through existing fresh native validation/probing. Stale historical stats do
not establish that validation. The blocked-old-family thirty-second group remains
separate from actual physical-interface source invalidation.

The native close and role wrappers additionally commit only to the captured
original generation, under the existing native connection lock, and delegate to
the ordinary native close/role implementation. A replaced generation, abandoned
path or closed connection is a no-op. The genuine native negative toggles
unvalidated/draining/missing-CID state and replaces an actual path object between
snapshot and mutation; old close/status attempts must leave the replacement and
native control queue unchanged, while a current-generation close still works.
Neither a status-only getter nor G3's identity-only generation getter is treated
as usable-path evidence. No Host permission, owner, stream/identity, default G1
activation, wire protocol, dependency or shared cross-user state changes.

Native acceptance, existing locked same-source harnesses:

```sh
# Both db731 REDs must become GREEN; keep all remote_state native controls.
<iroh-lib-test> socket::remote_map::remote_state::tests:: --nocapture
# Native readiness/old-generation/close/reset controls and all prior path_move tests.
<noq-proto-lib-test> --exact tests::path_move::native_pruning_snapshot_rejects_unvalidated_draining_replaced_and_closed_paths --nocapture
<noq-proto-lib-test> --exact tests::original_send_half_is_pending_before_write_and_between_real_acks --nocapture
<noq-proto-lib-test> tests::path_move:: --nocapture
```

Preserve ordinary p2p and Carrier compilation/lints. Then repeat the original six
strict single/pool × v4→v6/v6→v4/Relay arms (new private root for each):

```sh
python3 -BS tests/network/g6_steady.py --case steady-monitor-v4-v6 \
  --network-test-bin /absolute/path/to/same-source-network-test \
  --gate /absolute/path/to/existing-reviewed-udp-gate.so \
  --root /absolute/path/to/new-private-evidence-directory
```

Other exact case names: `steady-monitor-v6-v4`, `steady-monitor-relay`,
`pool-steady-monitor-v4-v6`, `pool-steady-monitor-v6-v4`,
`pool-steady-monitor-relay`. Preserve all original 18 switch/cause controls too;
unsupported single-path-loss and sibling-only connection-loss results cannot be
relabelled success. The strict original request must actually return exclusively
over the target family in both directions, both native selections must name it,
inside its same five seconds; all hundred unique thirty-second samples and gap
events, original identities/connections/dispatches and cleanup still apply.
No relaxed collector, payload replay, retry/grace or changed threshold is present.
The independent end-to-end empty-before-first-write scenario will be a subsequent
fixture slice; the current native half + scoped policy controls do not falsely
claim that full workflow has already run.

MacLab only ran rustfmt/diff and pure source/fixture controls. The new three-vendor
tail preserves all previous review/RED bytes, full original source maps and exact
inverse/replay, audit/registry/license policy and both product/audit locks. Source
guards additionally compare original native ACK, close, role, idle-setting,
preparation and probe-scheduler functions byte-for-byte. Tests require no `.git`
or historical Git object. G1 dynamic and G3/RESET trees remain independent; future
union must replay each reviewed tail against its real predecessor, not copy this
review ledger or a vendor directory over another tree.
