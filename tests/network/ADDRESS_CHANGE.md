# G6: owned-process address change, and the remaining G4/G7 work

This test increment is based on `7708a4b21`. It changes no product, dependency,
CI gate, timeout, permission, system interface, route or public service. The
actual process run is Linux-only. The source-only Mac runs lightweight Python
controls, never product binaries or builds.

## Evidence and priority

The frozen Project 4 snapshot has SHA-256
`72ed2dfbd8132138f2d21c2e5fa6c008aff41b1f16daf2b685077b2d01a6129c`.
Its P2.4 and QA.1 records retain real PTY continuity, single effects, 70-second
idle/330-second use and two-hour direct/private-Relay results. They do not prove
physical network switching, new cold NodeID discovery, mobile power or every
new pool behavior. The authoritative inherited requirements remain
[network-inheritance](../../docs/architecture/network-inheritance.md), especially
G4/G6/G7 and their independent deadlines. The following is an implementation and
acceptance order, not an update claiming those groups complete.

| Priority | Current gap / existing proof | Smallest executable next step |
| --- | --- | --- |
| 1: retain usable authorized infrastructure | G4 single-force/on-off, token/TLS/V3 and explicit OS DNS restrictions exist in the separate infrastructure slice. The two-to-four-source pool `956b218bc` passed 61 compiled controls and lint independently, but selected-Relay loss made its original Read exceed five seconds. Bad approved redirecting entry, original Shell/Input/Receipt and force port80 controls passed. | Preserve that red. Observe home loss, report/probe, registration, original exchange and authenticated redial on one monotonic timeline. Prefer an upstream native home-loss full-report trigger with a single pending report; do not fake a major OS change or replace the principal Endpoint to green one view. No such product change is made here. |
| 2: prove actual tuple change | `7708a4b21` has the bounded metadata-free mobile notification bridge and stale-foreground guards. A delivered hint or mocked callback does not prove address migration. | Run the three owned-process controls below for IPv4 and IPv6. Preserve the same CLI/Endpoint, identity, Node, Host, Shell and receipt. Then use real owned devices for independent NIC/prefix/family/TUN/foreground cases. |
| 3: quiet and close correctly | Existing idle and long-use business tests and no-idle-callback unit tests are useful narrow proof. They do not give a complete clocked packet/connection set or energy measurement. | Reuse the existing UDP observer and process/resource collectors for a frozen quiet interval, first business response and close. Record missing clocks/connections as unknown; compare FD/thread/CPU/PSS and actual packet counters before/after. Do not infer phone power from TCP bytes or a missing trace. No timer is added to product code. |
| 4: cold authorized lookup | V1 system-configured DNS with `Never` fallback constrains the resolver used by selected Relay origins. It is not Pkarr/DNS cold NodeID lookup, and OS resolvers/forwarders remain OS policy. No mDNS or public registry is enabled. | Before enabling one owned registry, obtain the existing upstream builder's controlled HTTP-client seam. Preserve upstream Pkarr signature/protocol code, separate read/write scope, and test own redirect/proxy/wrong-root receivers before cold lookup. Keep original three-round 20/30/15/2/8-second scenario contracts. |
| 5: policy import and preferences | Force and automatic are distinct real choices. Current native Endpoint TLS roots are shared, so unlike per-origin tokens, distinct custom CAs cannot be isolated; the pool rejects mixtures. Signed provisioning/revision rollback and H preferred/successor/fallback/dwell remain absent. | Keep rejecting unsupported fields. Introduce only a separately authorized, effective policy/API step with signature/revision and source-boundary controls. Do not rename force into a synonym or claim native automatic selection implements preference. |

The previous proposal's principal missing evidence was actual failure-to-first
business timing and the distinction between notification, tuple change, native
registration and usable original business. Pkarr still lacks a public controlled
HTTP-client injection in this pinned builder: filtering returned records is too
late for redirect/proxy privacy. Adding a custom HTTP/protocol implementation or
vendor copy would increase maintenance and is not part of this test increment.
Existing local Relay conformance must continue to cover implicit proxies,
redirects and origin/TLS boundaries; this driver creates no infrastructure at all.

## Real process contract

`address_change.py` reuses `tests/runtime/verify.py`'s `Lab`, the existing isolated
fixture cleanup, `tests/recovery/receipt.py`, `effect.py`, and `udp_gate.c` mode4.
`7708a4b21` predates the cleanup integration: combine the reviewed `bf90c72da`
prerequisite (already in `5d242c459`) before running real cases. Missing or
incompatible cleanup rejects before directory writes, binary execution or
socket creation. This branch does not copy the helper or implement Host auth.

The test-only `AddressFlow` forwards opaque UDP between one fixed owned client,
one fixed owned server and two prebound egress sockets. It has three forwarding sockets, one extra IPv4 numeric-port reservation,
one bounded-wait thread, no payload parser, stored datagrams or user target.
All endpoints must be literal same-family loopback. The extra reservation prevents the new IPv4 egress from reusing a native
endpoint port matched by the bypass gate. The old egress remains bound
and drops late packets after the atomic handoff. Existing child-only UDP gates
block each native endpoint's bypass destination port; the blackhole control must
also fail to obtain a business response, so an unblocked bypass cannot fake a
successful migration. No process-wide/system network rules are changed.

- `stable`: same real terminal Read succeeds over the unchanged forwarding route.
- `rebind`: IPv4 changes the server-observed source from `127.0.0.1` to
  `127.0.0.2` **and** a different port, using Linux's existing loopback semantics.
  IPv6 changes only the `::1` source port. No IPv6 alias or prefix is configured.
  One original Read must succeed within its original five seconds. Timing starts
  before the atomic handoff. Both directions must actually pass through the new
  egress and neither may continue forwarding on the retired egress.
- `blackhole`: the same handoff retires the old path and forwards nothing on the
  new one. The original Read must not obtain a business reply in its five-second
  budget. A business refusal is not the expected network negative. The original
  Node/Host/Shell and local authenticated original receipt must still be intact.

All cases issue one admitted Input before the fault, require its matching digest
and generation and one exact Shell-PID effect, and never replay it. Successful
stable/rebind cases also revoke permission and check a separately counted denied
Input and Read without another effect. The same existing client must use its
primary IP connection with zero authenticated reconnections or isolated owners.
The driver checks original Node and Host records and the original receipt again;
closing the client must not restart or redirect work to another target. Cleanup
uses the existing authenticated End API and requires its private receipt.

This is NAT/address-tuple migration, not a claim about physical NIC notifications,
Apple fast/ordinary source selection, TUN filtering, NAT64, IPv6 privacy/prefix
change, cross-family migration, mobile background execution or battery cost.
Those remain distinct real-topology G6/G7 obligations. The forwarding fixture's
own polling thread is not a product wakeup measurement.

## Independent execution

Use an existing Linux `khor-peer` with `p2p` (or `peer-relay`) and ordinary Node and
Host binaries from the same candidate. No QA product feature or Relay is required.
Compile only the existing test interposer on the independent executor:

```sh
cc -shared -fPIC -O2 -Wall -Wextra -Werror tests/recovery/udp_gate.c -ldl -o PRIVATE_UDP_GATE
python3 -B tests/network/address_flow_test.py
python3 -B tests/network/address_change.py --peer PEER --node NODE --host HOST --gate PRIVATE_UDP_GATE --family ipv4 --case stable --root NEW_PRIVATE_ROOT
```

Run each of `stable`, `rebind`, `blackhole` once for each of `ipv4`, `ipv6`, always
with a different new private root. Requested IPv6 failure is preparation failure,
not a green skip. Keep all six original results, exact source/build/features and
interposer hashes. A blackhole red control passing does not replace either green
case. There is no CI edit or changed existing G1–G8 gate in this increment.

`result.json` contains only fixed phases/kinds, scalar relative timing/counters,
mode/family/case enums and boolean original-owner proof; no addresses, payloads,
IDs, paths, credentials or untrusted stderr text are exported. Child stderr and
the existing cleanup receipt stay beneath the private run. Unsupported dimensions
are explicitly unmeasured. The Mac can run the Python controls and `--help` only;
the Linux-only actual second IPv4 address control is a reported skip there.
