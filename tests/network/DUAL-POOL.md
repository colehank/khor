# Independent G6 two-origin pool control

These opt-in cases use the same owned new user/network namespace, lo-only
inventory and UDP gate as the original dual-stack fixture. The fixture binds two
separate real HTTP Relay servers on independent loopback origins and loads the
normal `self_hosted_auto_pool` automatic-selection profile. It requires an actual
two-entry Relay map. Both endpoints bind NativeAuto; no production or vendor
source changes are required. Single-Relay monitor cases remain separate controls.

Run on Linux as an ordinary user, with the rebuilt network test binary and owned
UDP preload gate (the launcher does not build either):

```sh
python3 -B -S tests/network/isolated_prefix.py --change native-dual --case pool-monitor-v4-v6 --network-test-bin /absolute/network-test-binary --gate /absolute/udp-gate.so --root /new/private/pool-v4-v6
```

Repeat with `pool-monitor-v6-v4` and `pool-monitor-relay`, each with a new root.
The exact ignored test is
`p2p::recovery_tests::dual_pool::same_native_pool_endpoint_crosses_families_without_redial`.
The original single-Relay test name and case names remain available.

Before faulting, the first real business reply must exclusively increment the
requested direct-family STREAM counter while the Relay STREAM counter remains
unchanged. The other family is blocked from before endpoint creation. Faults then
block the first family (or all UDP for the Relay control), retaining both Relay
servers. The original request has one five-second deadline, with no application
replay, redial or replacement of the authenticated connection. Counts must remain
three requests, three business calls and one held dispatch. Separate controls distinguish the Host's initial authorization from the
transport's later permission barrier. One already-dispatched held response is
ACKed before permission is removed: delivery must fail, with exactly one extra
control request and no replay. A validated disallowed-route policy then exercises
wire()'s real check_policy before stream creation, requiring zero extra dispatch.
These controls do not call an authorization closure early just to manufacture a
pass, and route policy denial is not described as revoking a user grant.

The separate production Host test
`peer::terminal::tests::source_pair_revocation_denies_terminal_read_before_any_stream_send`
uses TerminalClient, an actual attached view and `set_pair(false)` on the source.
It requires failure before any additional request STREAM frame, retained original
connection identity and no completed business evidence. Existing response-ready
revocation race controls remain unchanged. Cleanup closes
both endpoints, drains the serving task, shuts down both Relay servers and resets
the gate; an interrupted controller kills and reaps only its owned test process.

As with the original monitor fixture, `target_ip_delivery_proven` remains false:
success demonstrates timely original business recovery, and does not claim the
requested alternate IP family carried it. Numeric path counters preserve that
measurement separately. This is authenticated network-stream evidence, not PTY,
Host-grant, physical-device or NAT64 evidence.

Offline controls:

```sh
python3 -B -S tests/network/dual_pool_test.py
python3 -B -S tests/network/isolated_prefix_test.py
```

RED: the initial pool marker refusal test failed because a marker containing only
`passed` and a pool case name was accepted. GREEN: missing/one-source pool,
replayed counts, late replies, missing UDP drops, replaced identity and missing
policy/response-permission evidence are refused. Three new and seventeen existing Python tests
pass. Rust compilation, formatting and real Linux results require external
validation; none ran on the source-only Mac.

The original six-case run's three pool failures are retained in
`resume-0431/both38/priv04/ns34/both38/saved`. They received the original recovery
reply, then failed the initial incorrect assumption that the low-level
exchange_until permission callback prevents the initial send. Product Host
TerminalClient performs its initial authorize separately; this fixture now tests
those two contracts separately. No historical failure is relabeled as success.
