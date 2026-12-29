# G3 borrowed-exit Host outage matrix

Frozen source baseline: `02f6b32d35e20ed630678e60ebb9bab31c63aa5c`.
This is test-only integration using real `khor-route` Hosts, private authenticated
Relay, real QUIC, the existing browser lease HTTP upgrade, authenticated loopback
CONNECT and a synthetic fixed TCP HTTP exit. It reuses `tests/recovery/relay_gate.py`
unchanged. The transparent WebSocket V3 gate drops only provider-origin business
datagrams while continuing native Relay control; tests require actual dropped
frames **and** new control Pongs before judging the outage.

On the authorized test machine use the same built route and Relay fixture binaries
already used for recovery tests (Relay supports `http TOKEN BIND ADVERTISE_URL`):

```
python3 -B tests/browser/outage_matrix.py \
  --route /absolute/bin/khor-route --relay /absolute/bin/relay-fixture \
  --root /short/private/fresh-browser-outage
```

Root must be new and shorter than 60 encoded bytes. No namespace, network config,
trust store, system proxy or external target is changed. All targets and Relay
are loopback, each case has exclusive identities, exit grant, Hosts and sockets.
Do not use an installed production Host, shared identity or public Relay.
No build, SSH, GUI or matrix run occurred in the source-only checkout.

The fixed order is one-way, half-close, no-path. Each first obtains a real lease
and CONNECT, sends exactly one GET, and waits for the target to observe it. Then
it blocks provider data before permitting the target response:

- one-way: demonstrate dropped data plus living control, then restore forwarding;
  the **original** stream must deliver marker and EOF without another GET.
- half-close: same fault with the consumer's write side shut down after its GET;
  read-side delivery must still recover on the original stream. Immediate EOF
  during fault is a retained red result, not a pass or retried request.
- no-path: strict relay_only has no authorized alternative; keep the fault until
  the Host closes/resets the original tunnel, without delivering a marker.
  The actual proxy absolute deadline is 30s (`browser/proxy.rs`), not the desktop
  initial/retry first-response 5s. The observer allows 32s for EOF observation;
  no production timer changes. A socket timeout is a red result, not observed EOF.

All three then **explicitly** close the old lease, clear the fixture fault and
request one new lease with the exact old scope/exit/authority. One new GET must
succeed; total target GETs must be exactly two. Finally the owner sets that grant
TTL to zero and a same-scope lease must return HTTP 403 without another target
GET. Hosts remain the same Popen processes through fault/retry/revoke. This is
an explicit protocol-level retry, not proof of the GUI recovery button.

Every case retains `result.json`; summary includes all three, including red.
Fixed error class and phase avoid exporting credentials or untrusted messages.
Raw stderr remains private under the run directory. Result records original
flow time, EOF/reset, GET counts, drops/Pongs, scope-preserving retry, refusal,
all issued proxy ports closing and all owned child PIDs reaped. Forced kill is
retained and fails acceptance. A red in any case makes exit nonzero; it cannot
be cancelled by another successful case. Do not rerun a failed case to replace it.

`complete:false` is intentional: this matrix does not launch Wry/WebKit, measure
pixels, preserve a PTY, validate the desktop 5s observation, or prove physical
WAN recovery/cost. Its old session is the same browser lease and original tunnel,
not a Shell. Same-host isolation cannot prove every possible policy leak; the
no-extra-GET assertion and strict single-Relay configuration are its actual scope.
Native/physical acceptance remains required. Do not widen a timer to pass it.

Lightweight validation, mocking only test controls and not claiming integration:

```
python3 -B -m unittest discover -s tests/browser -p test_outage_matrix.py
```

Three checks reject empty-body “recovery”, delayed/unbounded no-path completion,
and a denied lease being treated as usable credentials. To investigate a red,
retain its exact source/binary hashes, result and private logs; no product repair
is included in this branch. Coordinator runs the unchanged integration before
any separately reviewed product fix.

### stdin lifetime and final teardown checks

All long-lived Relay/Host children receive an anonymous stdin PIPE owned by the
harness. Inheriting CI/WSL EOF would instruct the Relay to exit immediately; such
setup results remain failed evidence, not product outage failures. Readiness
requires an actual JSON line and all previously started children still alive.
Command boundaries, initial lease/CONNECT, fault admission, original completion,
manual retry and revoke recheck child liveness. Before any intentional shutdown,
`pre_cleanup_children` records exit codes and `premature_child_exit` fails the case.
The phase differentiates provider/consumer startup from the actual fault.

Cleanup closes only owned stdin/stdout pipes and sockets, requests SIGINT and
reaps children. Forced kill or cleanup errors are retained and fail acceptance.
`lease_ports_closed` stays null when setup never supplied and successfully opened
all issued proxy ports, or when a child died early. Only ECONNREFUSED while the
Hosts remain alive proves lease-port closure; permission or timeout is not closure.
The target's non-daemon handlers are joined after shutdown, **then** the final GET
count must still equal exactly two. A late third GET fails the case even after
all earlier assertions succeeded. `final_get_count_valid` records this independently.
