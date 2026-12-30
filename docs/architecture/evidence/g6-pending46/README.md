# Independent unwritten-stream and other-empty-connection QA

Production is frozen at 4f151df77: its twelve independent Turing/WSL strict
single/pool × family/Relay arms each completed one hundred original requests over
thirty seconds, without reconnect, old-path revival or replay. This slice changes
only ignored network fixtures, their strict standalone collector and documentation.
It is not a replacement for those original cases or a physical-interface epoch test.

Five new cases cover two missing workflows. `empty-first-v4`/`empty-first-v6` and
their `pool-` variants start with direct UDP blocked, complete one genuine Relay
bootstrap and wait for original FIN confirmation. Then they open the original
bidirectional stream and write **nothing**. After allocation the owned UDP gate permits the target family, and the original
already-started native NAT traversal must establish the real target path;
both original native selections must agree before the first write. The actual
original stream is then written/finished once, its exact length-prefixed reply
and native FIN confirmation are required, and both actual STREAM directions must
exclusively use that target family. The deadline starts before empty allocation,
preparation and waiting: the whole operation must remain under the same five
seconds. Neither waiting nor native validation counts as business progress.

`pool-other-empty` keeps the original connection idle after confirmed bootstrap,
and opens a still-unwritten half only on a second genuinely different original
native connection to that same owned peer. Both owned pool origins remain real.
Native validation must actually establish both IP families on the original idle
connection and actually close a redundant IP, leaving at most one before any new
original write. The sibling's half cannot act as the original connection's work
marker or supply its path event evidence. Only afterwards does the original
connection open/send its one unique test request. The sibling never sends an
application STREAM frame, never substitutes its reply, and is explicitly reset
and closed during owned cleanup. These are two connections, not two devices.

All cases verify unchanged original client/server identities/connections, zero
reconnect/isolation, exactly bootstrap+one original request/delivery and no held
dispatch. Measured original STREAM TX must not change during empty preparation;
business receive count must remain one until that first write. The native event
watcher is subscribed to the original connection handles only, bounded to sixty-
four events and strictly joined; lag/end/unknown evidence fails. Closed idle IP
paths must not have carried STREAM data. Default source/owner/permission behavior,
path admission, original native probe/idle/capacity budgets and production APIs
are untouched. The collector does not accept an old steady result or a sibling
success as a substitute.

The existing verified lo-only namespace/UID/gate launcher, original ninety-second
process bound, finite owned process cleanup, existing synthetic Relay fixture,
NativeAuto binding and original native NAT traversal are reused. No candidate
injection, extra prepare/probe, retry or backoff bypass is issued. No
new production test hook, framework, dependency, external node or system-wide
configuration is introduced. The fixture uses only new synthetic identities and
its existing private temporary stores.

Acceptance host: build the same source using the existing p2p and Carrier test/
lint commands, then run each independent case with its own new evidence root:

```sh
python3 -BS tests/network/g6_pending.py --case empty-first-v4 \
  --network-test-bin /absolute/path/to/same-source-network-test \
  --gate /absolute/path/to/existing-reviewed-udp-gate.so \
  --root /absolute/path/to/new-private-evidence-directory
```

Other exact case names: `empty-first-v6`, `pool-empty-first-v4`,
`pool-empty-first-v6`, `pool-other-empty`. No local native execution is claimed.
Any original native validation failure is a real preparation RED, never a
skip, grace or claimed business success. Preserve that phase and actual output.
Keep all original eighteen switch/cause and six steady collectors unchanged.

MacLab source-only checks:

```sh
python3 -BS tests/network/g6_pending_test.py
python3 -BS tests/network/g6_steady_test.py
python3 -BS tests/network/g6_path_diagnosis_test.py
python3 -BS tests/network/dual_pool_test.py
python3 -BS tests/network/isolated_prefix_test.py
```

The pure refusal controls separately reject absent original IO, pre-first-write
STREAM activity, a sibling marker leak, missing dual native opens/real close,
late work, identity/connection changes, event loss, output duplicates, boolean
counters, changed pool scope and unconfirmed cleanup. Source review must verify
that all vendor/production files remain byte unchanged from the frozen parent.
G1 producer and future same-clock witness changes remain in their separate tree.

## Preserved first-run preparation failure

The first five Turing arms at 281973d27 failed before any first write with
`owned native dual candidates not available`; bootstrap and cleanup succeeded.
That fixture incorrectly treated `Endpoint.remote_info().addrs()` as the original
connection's QNT candidate inventory. It actually reports RemotePathState paths,
which need not contain either IP family while all UDP is deliberately blocked.
The existing alternative-preparation API also consumes that known-path map and
is not an initial QNT-candidate discovery operation. The correction removes both
circular preparation steps. It opens the unwritten stream while UDP remains
blocked, then permits UDP and observes the already-started native traversal.
The original five-second absolute deadline, all real path/IO/FIN/identity gates
and the idle-other-connection negative remain unchanged. If native traversal
cannot finish within that original deadline, the case remains RED; it does not
request another round or treat candidate knowledge as path readiness.

The next native five-arm run at 78b158526 completed all original IO and cleanup
gates, but all five collectors rejected the result because libtest's unfinished
`test … ... ` prefix shared its line with the first result marker. The producer
now emits a leading newline before that marker. The parser remains anchored at
column zero, rejects a prefixed marker and still rejects duplicate results; no
output-scanning exception was added. This presentation fix needs a same-source
native rerun; offline replay of the preserved original fails as before.

Offline replay also exposed a second fixture-ordering defect in the pool's
positive arm: both selected-path snapshots could become ready before the spawned
event consumer had consumed the corresponding original Opened event, and while
transient same-family native path objects still exceeded the collector's original
two-IP bound. Native `passed` had not enforced those collector gates before the
write. The same original readiness loop now waits for the target Opened event
and at most two original IP paths, then explicitly rechecks both before the first
write. No event is synthesized, no capacity is raised, and no deadline is reset.
The preserved failing raw pool result remains rejected by the unchanged parser.
