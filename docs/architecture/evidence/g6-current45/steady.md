# Independent original-carrier and long-stability group

This group retains the original G6 switch suite unchanged in meaning. Existing
monitored success permits Relay fallback and truthfully records
`target_ip_delivery_proven=false`; it is not proof of a target IPv4/IPv6 STREAM
reply. These new cases add the stricter evidence instead of rewriting those
historical outcomes or weakening a production path admission rule.

Six explicitly isolated cases cover single/two authorized Relay origins, IPv4
to IPv6, IPv6 to IPv4, and direct to retained Relay. The same original switch
request keeps its absolute five-second deadline. Both ends must select the
expected current carrier, and genuine STREAM reception must increase exclusively
on that carrier at both ends. A successful reply on another legal carrier stays
valid for the original suite but is RED for this stricter experiment.

Then the same original authenticated pair carries 100 unique requests over at
least thirty seconds, 300ms cadence, with each original five-second deadline.
Both actual native path event streams are subscribed before snapshots and
continuously drained during IO and cadence gaps. Any other selected carrier,
lagged/ended event stream or more than 256 events fails closed. This catches a
brief old-family selection even if it changes back before the next snapshot.
Every sample verifies both selected carriers, actual two-way per-path STREAM
counter progress (new paths handled separately from retired counters), original
identity/connection, no reconnect and exact delivery counts. Zero-progress idle
waiting, a hidden extra dispatch, duplicate payload sequence, old failed-family
selection, one-sided carrier evidence or an expired response cannot pass. The
original whole-test process limit remains ninety seconds. Existing pool route
and ready-reply permission negative controls run before long-stability samples.
Their separate request/dispatch counts remain explicit and are not merged into
historical original-switch counts.

The original bounded 128-row diagnostic collector is reused. It is flushed
between operations, before the steady phase and after every eight completed
requests. It never flushes within an active original IO deadline and its capacity
is unchanged. Fourteen overflow markers must all report zero; all 100 actual
numeric sample rows and original switch facts must be present. No sensitive
addresses, endpoint IDs, private paths, payload text or tokens enter the summary.
Cleanup and the actual native test's successful exit are mandatory.

This injects blocked IP families, not removal of real interfaces. It tests that
the blocked old family does not become the selected business carrier during the
observation. Native bounded revalidation/probes of a retained candidate are not
misclassified as business revival. This does **not** claim an obsolete platform
report or interface epoch cannot restore a retired candidate. That requires a
separate source/epoch fixture and remains a named gap, alongside physical NIC,
mobile, NAT64 and Apple sending checks. No production logic, candidate filtering,
retry/backoff, permission or default policy is changed by this test slice.

Source-only controls:

```sh
python3 -BS tests/network/g6_steady_test.py
python3 -BS tests/network/dual_pool_test.py
python3 -BS tests/network/isolated_prefix_test.py
```

Acceptance host only, using the existing reviewed UDP gate and same-source
network test binary:

```sh
cargo test --locked --offline -p khor-network --features p2p --lib --no-run
python3 -BS tests/network/g6_steady.py --case steady-monitor-v4-v6 \
  --network-test-bin /absolute/path/to/same-source-network-test \
  --gate /absolute/path/to/existing-reviewed-udp-gate.so \
  --root /absolute/path/to/new-private-evidence-directory
```

Other distinct cases: `steady-monitor-v6-v4`, `steady-monitor-relay`,
`pool-steady-monitor-v4-v6`, `pool-steady-monitor-v6-v4`,
`pool-steady-monitor-relay`. Every run needs a new private root. Preserve each
original switch suite result independently. Missing target-family qualification
or actual STREAM evidence remains RED; do not retry, replenish budget, relax
thresholds or substitute Relay success for a target-IP claim. This source-only
submission makes no assertion that these stricter cases passed in execution.

## Diagnose existing frozen-binary output without another network run

```sh
python3 -BS tests/network/g6_path_diagnosis.py \
  --stdout /absolute/path/to/existing-network.stdout \
  --case steady-monitor-v6-v4 --exit-code 101
```

Supply the actual native test exit code. RED remains exit 1 and is explicitly
reported as failed; invalid/incomplete evidence is exit 2. Exit zero requires
all original strict `g6_steady` checks, not merely a diagnosis. Output copies
only fixed classes and validated numeric stages/families. In existing WSL
failures, phase8/part2 distinguishes the target-selection wait after the correct
original reply, with server-only target-family UDP/path evidence. Live snapshots
omit closed paths, so absent caller paths do not establish that the network
never worked. Earlier server selection cannot prove its final state, and two
separate endpoint snapshots are not proof of the same admitted bidirectional
path or of target-carried original STREAM delivery.

## Bounded native lifecycle observations

The stricter cases additionally subscribe to both original native path event
streams before the fault. At most 32 events are recorded in the existing bounded
memory collector, with numeric family, local-only ordinal and final counters
from actual Closed events. Ordinals do not expose native path IDs or addresses.
Observation timestamps are reader clocks, not claimed native event emission or
linearization times. Cross-endpoint event delivery is not a global order.

The wrapper returns the exact original future result. Its own event cap, lag,
end or unknown event marks diagnostic incompleteness and stops observing while
the original request continues under its original absolute deadline. It never
cancels, retries, delays expiry, prepares or selects a path. No production or
default test path is changed. Original RED gates and prior results remain intact.
The existing pure diagnosis script recognizes both live snapshots and these
Closed-event facts, while still refusing to claim that one-sided traffic proves
the same bidirectionally admitted path or original target STREAM delivery.
