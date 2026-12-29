# G6: owned-process address change, and the remaining G4/G7 work

The original loopback-only test increment is based on `7708a4b21`. It changes no product, dependency,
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


## Separate fresh-namespace documentation-address extension

The `842f7002f`-based extension adds **only** `isolated_prefix.py`, an explicitly
separate Linux entry. It does not weaken `AddressFlow` or the original six
loopback cases. The common opaque forwarder and business runner are reused;
normal `address_change.py` still accepts only same-family literal loopback.
No product, C interposer, permission, default feature, CI or recovery timer changes.

The ordinary-user controller owns the child created by `unshare -Urn`. Before
any mutation, both sides compare the inherited original user/net namespace
references with the child's actual namespaces and require the exact one-user
root mapping. The parent separately verifies its **Popen-owned child's** procfs
namespaces and UID map and approves that exact child on an inherited Unix
control socket. The child requires that socket's kernel peer PID to be its
controller parent. Direct child flags without this handshake are rejected.
No unrelated process is enumerated or signalled.

The child then requires only `lo`, the expected loopback addresses, no default,
gateway, multipath or other-interface route, and no unexpected address. Both
IPv4 and IPv6 route tables are checked. It changes only that new namespace's
`lo` link state and adds the two fixed documentation addresses with host masks;
IPv6 `nodad` applies only to those two synthetic lo addresses. It changes no
host interface, host route, sysctl, TUN, resolver, user data or named persistent
namespace, and never invokes sudo. Each mutation rechecks the namespace and lo
scope. Both added addresses and their masks must really be present afterwards,
and ordinary UDP binds to each must succeed. Missing unshare/ip permission,
IPv6 capability, controller access or namespace prerequisite is a named
preparation failure, not a skip or success.

The controller validates root-owned, executable, non-writable, non-setuid system
unshare/ip tools before namespace creation. The child pins the approved ip path
and inode/mode, rather than requiring its owner to look like UID 0 inside the
mapped namespace: actual host-root files are unmapped there. No arbitrary
command/address/interface is accepted. Initial proxy/preload/gate environment
is cleared before the controller launches the child; the existing UDP gate is
then applied only to the owned Khor children as before.

| Change enum | Fixed isolated source bindings | Evidence scope |
| --- | --- | --- |
| `ipv6-identifier` | `2001:db8:aa::2/128` → `2001:db8:aa::3/128` | Same /64, different interface identifier, same UDP source port. This is a controlled privacy-style source tuple, **not** proof of kernel-generated temporary addresses or OS source selection. |
| `ipv6-prefix` | `2001:db8:aa::2/128` → `2001:db8:bb::3/128` | Different /64 source prefixes, same UDP source port, entirely within the new lo-only namespace. |
| `ipv4-address` | `192.0.2.2/32` → `192.0.2.3/32` | Different IPv4 source address with the **same** UDP source port. |

The native client/server still bind loopback in that same new namespace. Only
the forwarding egress source changes. One numeric-port reservation on the native
loopback address protects **both** same-port documentation egresses from the
existing destination-port bypass gate. No reuse/wildcard bind is introduced.
The retired egress remains bound but cannot forward after the atomic switch;
foreign-client/target and retired-packet rules are unchanged.

For each change, run the existing `stable`, `rebind`, `blackhole` cases in a
**different new private root**. They retain one original PTY, client Endpoint,
Node/Host, shell PID, admitted Input/digest/generation/receipt and exact effect.
Rebind timing still begins before handoff and the one original Read has its
original five seconds. Its actual selected primary IP path must keep zero
authenticated reconnections/isolated owners, and both directions must really
traverse the new egress with no retired forwarding. The blackhole must receive
fault traffic but no business reply; a refusal is not the negative. Stable and
rebind also retain the separately counted post-revocation denied Input/Read and
no second effect. Cleanup still uses the reviewed authenticated End receipt.

```sh
python3 -BS tests/network/isolated_prefix_test.py
python3 -B tests/network/address_flow_test.py
# Existing, independently built Linux tools and the unchanged PRIVATE_UDP_GATE:
python3 -BS tests/network/isolated_prefix.py --peer PEER --node NODE --host HOST --gate PRIVATE_UDP_GATE --change ipv6-identifier --case rebind --root NEW_PRIVATE_ROOT
```

Repeat that last entry separately for all three change enums and all three cases;
keep all nine receipts and the original loopback matrix. Do not rerun/filter a
failed result into success. The source-only Mac runs the pure isolation controls,
original lightweight loopback controls and `--help`; it never runs unshare, ip,
product binaries or builds. The original controls remain seven ordinary passes
plus the existing Linux-only second-loopback-address control on Mac, not a new
IPv6 preparation skip.

The wrapper's public output contains only fixed change/case/phase/failure enums.
Private `result.json` adds bounded counters and booleans, never addresses,
namespace identifiers, raw tool output, payloads, grants or peer IDs. It explicitly
separates configured distinct sources/port/prefix relation from actual new-source
bidirectional forwarding. Stable and blackhole cannot claim an observed prefix
change from their prebound configuration; only real rebind counters plus the
original business reply establish it. Product child stderr and the existing private
cleanup evidence remain in the owned run; raw tool/controller stderr is not exported. Controller interruption forwards to
the child for owned cleanup; forced cleanup timeout fails and never passes.
The unnamed namespace disappears once all owned children and sockets close.

This proves source-address/prefix tuple migration in controlled real processes;
it is **not** a physical NIC, mobile notification, SLAAC/temporary-address policy,
TUN, real NAT, cold discovery or power result. Dual-stack is still unmeasured:
this CLI fixture binds a single family, so two independent single-family runs
cannot establish simultaneous migration of one dual-stack Endpoint. Cross-family
forwarding and real NAT64 remain outside this increment.


## Same native Endpoint: isolated authenticated dual-stack streams

The single-family PTY matrix above remains independent and unchanged. This
additional opt-in test uses `khor-network`'s existing `cfg(test)` native-auto
fixture and local HTTP Relay, without introducing a public mode, custom TLS
exception, vendor modification or production feature. The public production
native-auto constructor requires HTTPS and offers no public controlled local-CA
combination; the test does not evade that boundary. It disables public discovery
through the existing fixture policy. No public service or host interface is used.

`--change native-dual` uses the same parent-confirmed fresh user/network namespace
and lo-only inventory checks before adding four fixed documentation host addresses
(two v4 `/32`, two v6 `/128`). It launches only the explicitly supplied prebuilt
network lib-test executable with one exact ignored test, not Peer/Node/Host or a
second Shell. Missing prerequisites, zero selected tests, missing/duplicate result
markers or failed preparation are failures, never skips. Each run owns a new
private root and one child process; interruption kills and reaps that child, and
its local Relay and sockets disappear with the process/unnamed namespace.

The existing native iroh caller and receiver both retain their original Endpoint.
The test requires native wildcard v4/v6 sockets, the original authenticated peer,
and **both open IP-family paths in one snapshot of that same connection**. An
initial bootstrap echo may use the local Relay and is reported separately. The
Relay server is then actually shut down. The UDP interposer's new explicit mode5
blocks the unwanted semantic destination family (including v4-mapped v6), per
datagram even in mixed `sendmmsg` batches. Modes0–4 and the 24-byte ABI remain
unchanged. A first single authenticated request must reply using the required
family in five seconds; only then does the test flip the blocked family.

- `v4-v6`: first real direct business uses v4, then one new request must reply on
  selected v6 within its original five seconds measured before fault injection.
- `v6-v4`: the symmetric original-connection case.
- `no-path`: first real direct business uses v4, then both UDP families are blocked
  with Relay still closed. The one new request must reach its original five-second
  `Elapsed`, with no new application receipt. A refusal/early closure is not the
  expected network negative.

All three require actual post-fault dropped UDP, unchanged connection stable ID
and cryptographic peer identity, zero authenticated redials/isolated channels,
exact echo bytes, one dispatch of the first request and exact application receive
counts. Nothing retries or replays a request. Successful selected-family evidence
is sampled only after the real response, never inferred from configuration or RTT.
Fixed stage names plus bounded timings/counts/booleans are retained privately;
no addresses, Node IDs, text, grants or payloads enter the result. A controller
resource ceiling of 90 seconds is not a new business deadline.

Independent Linux executor (ordinary user; no sudo, external NIC or route):

```sh
# Build on the independent executor, never the source-only Mac:
cargo test --locked --offline -p khor-network --features p2p --lib --no-run
cc -shared -fPIC -O2 -Wall -Wextra -Werror tests/recovery/udp_gate.c -ldl -o PRIVATE_UDP_GATE
python3 -BS tests/network/isolated_prefix_test.py
# NETWORK_LIB_TEST_BIN is the exact executable reported by --no-run above.
python3 -BS tests/network/isolated_prefix.py --network-test-bin NETWORK_LIB_TEST_BIN --gate PRIVATE_UDP_GATE --change native-dual --case v4-v6 --root NEW_DUAL_V4_V6_ROOT
python3 -BS tests/network/isolated_prefix.py --network-test-bin NETWORK_LIB_TEST_BIN --gate PRIVATE_UDP_GATE --change native-dual --case v6-v4 --root NEW_DUAL_V6_V4_ROOT
python3 -BS tests/network/isolated_prefix.py --network-test-bin NETWORK_LIB_TEST_BIN --gate PRIVATE_UDP_GATE --change native-dual --case no-path --root NEW_DUAL_NO_PATH_ROOT
```

Keep all three unfiltered receipts and the original single-family/loopback cases,
source/build/features and interposer hashes. Run the ordinary network lib tests
with both `p2p` and `peer-relay` independently to preserve existing policy coverage.
No automatic CI or product gate changes are made.

Scope is `isolated_native_authenticated_network_stream`: this **does not prove
PTY, Host grant/revocation, original terminal Input/receipt or mobile routing**.
The network exchange's permission callback guards recovery, not ordinary Host
business authorization, so no local callback is presented as a revoked-grant
proof. The prior PTY/authorization matrix supplies its own separate evidence.
This first dual increment changes family availability, not source address pairs
simultaneously; simultaneous renumbering, physical multihoming and NAT64 remain
unmeasured. Two independent single-stack connections never count as this proof.


### Dual-family timeout diagnosis (strict failure retained)

The first Turing run passed `no-path` but failed both positive cases: `v4-v6`
at `first_direct_business`, `v6-v4` at `changed_family_business`. Thus both failed
when a real response had to use v4. This is evidence to investigate, not an accepted
migration result. Mode5 affects **both** endpoints because the interposer is loaded
in their one test process; it drops every UDP datagram of the selected semantic
destination family. No local interface or route is removed. The bootstrap can
therefore leave an already selected v6 path blackholed while v4 is merely open.
An open PathList entry is not a new reachability/response guarantee.

The pinned default `BiasedRttPathSelector` gives v6 a 3ms RTT advantage and requires
5ms improvement for a same-tier switch. Its decision uses RTT rather than loss
counts. This is a plausible explanation for asymmetric v4 failure, not a proven
root cause; path lifecycle/selection and actual bidirectional counters must be
compared against the candidate dependency version (#770). No selector, transport,
five-second deadline or required result is changed in this diagnostic increment.

Private `network.stdout` now includes bounded numeric-only `G6_DUAL_TRACE` and
`G6_DUAL_SERVER` records. All clocks share one monotonic epoch initialized before
fixture startup. Trace phase codes: 0 setup, 1 bootstrap, 2 simultaneous paths,
3 Relay closed, 4 first direct request, 5 changed-family/no-path request,
6 after business completion. Event
codes: 1 request call, 2 periodic snapshot, 3 exchange completion, 4 selected-path
check completion, 5 phase boundary. `request_calls` counts application calls,
not proven wire transmission; `application_received` and `held_dispatches` are
actual server-side counters. Server events 1/2 mean received/finished reply.

Each path row is `[family, open_count, selected_count, udp_rx_datagrams,
udp_tx_datagrams, quic_lost_packets, min_rtt_us, max_rtt_us]`, with family0 meaning
Relay. There are always three aggregate rows (0/4/6), no per-path identifier or
address. Zero open_count distinguishes a disappeared path from a present path
with zero traffic. Caller snapshots every 250ms run only inside the existing
single request deadline, without new tasks, requests, retained payloads or extra
waiting. All new records share one fixed 128-record memory buffer and flush only
after business and owned cleanup; overflow is an explicit numeric counter. No
request-time diagnostic file reads/writes are introduced on NFS. Mode is the last
mode written by this test; `dropped_at_last_read` is explicitly a cached counter,
refreshed by existing phase-boundary checks and once after business (phase6).
Server snapshots occur only at actual existing request receipt/reply; no diagnostic
connection survives that stream handler.

`G6_DUAL_FAILURE` reports only numeric phase, part (0 setup, 1 exchange, 2 selected
path, 3 simultaneous paths), and whether the original error is typed `Elapsed`.
The original error still propagates. In the expected `no-path` case, phase5/part1
Elapsed is required and followed by the normal passing result; a marker alone is
never a pass. Examine whether v4 receives fresh packets, whether the selected v6
path remains open and accumulates losses, and whether the original request
actually reached the server before deciding a product or prerequisite cause.
The controller uses Python3.8-compatible byte slicing for the exact result marker.


### Separate native-monitor recovery with Relay retained

The original three compound-loss scenarios and their strict failures remain
unchanged. The following three **additional** enums use the production public
`exchange_until(..., monitor=true, ...)` recovery on the original connection and
original stream, without replaying application bytes. The controlled local Relay
remains running. They do not require two IP paths to stay open: the locked native
`apply_selected_path` deliberately closes redundant IP paths on the client.

- `monitor-v4-v6`: before Endpoint creation block v6; bootstrap once, await the
  actual selected v4 path at both ends of the original authenticated connection,
  then one real direct warm-up request. Unblock v6 and
  block v4 before one original monitored request.
- `monitor-v6-v4`: the reverse, starting with v4 blocked.
- `monitor-relay`: the same real initial v4 business, then block **all UDP** while
  keeping the local Relay. A successful exact reply is physically Relay-carried;
  this is not evidence of IP migration.

The readiness barrier observes both original native connection handles within
one existing five-second warm-up deadline before taking the STREAM baseline or
releasing the held reply. It reads path updates only: no application requests,
probes, endpoint recreation, deadline extension, or fallback are added. If either
end cannot select the required family in that deadline, preparation still fails.
This matters because selection is endpoint-local: a caller may already select
IPv6 while its peer still has only Relay selected. The earlier 2026-12-29
`both38c` evidence retained that asymmetry and correctly failed the unchanged
exclusive-STREAM criterion; adjacent `both38b`/`both38d` had both ends on IPv6 at
warm-up and passed that preparation. This fixture correction alone establishes
no production recovery defect and makes no claim that later fault recovery
passes; the original real-business and exclusion assertions remain authoritative.
Numeric-only readiness records use server event 3 and caller phase 7 event 6.

Initial direct evidence requires the desired family selected, actual new received
QUIC STREAM frames on it, **no new Relay STREAM frames**, unchanged Relay path
identities (internal comparison only), and the server's original request/reply
acknowledgement. Warm-up consumes one existing `held` request; exactly three
application requests total (bootstrap, warm-up, post-fault), one held dispatch,
unchanged peer/connection and zero authenticated redials/isolated channels are
required. No extra Shell or application retry is created. The existing permission
callback stays within this network fixture's existing authority model; this still
does not exercise or replace Host grants/revocation or PTY checks.

Native recovery may validate another path, use Relay, or both. For the two family
cases, successful reply is deliberately reported as `business_carrier:
mixed_or_unknown`, with `target_ip_delivery_proven:false`. Per-family aggregate
`frame_rx.stream` snapshots before/after the monitored exchange are evidence for
investigation, **not** a per-stream receive-path API or proof of a particular
reply's IP family. A selected target family alone never upgrades this result.
The all-UDP-blocked control reports `relay` because an IP reply cannot pass its
actual physical gate. Missing initial direct evidence, native failure, an early
Unresponsive outcome, late reply or wrong receive count remains a failed run;
there is no skip, retry, enlarged budget or acceptance of a business refusal.

Phase7 is direct warm-up, phase8 the original monitored request; their deadline
includes all native preparation and permission callbacks. The warm-up's ACK wait
shares its original five-second deadline. Fault timing starts before the gate
mode write, and the one monitored request has only its original five seconds.

With the same independently rebuilt network lib-test executable and gate:

```sh
python3 -BS tests/network/isolated_prefix.py --network-test-bin NETWORK_LIB_TEST_BIN --gate PRIVATE_UDP_GATE --change native-dual --case monitor-v4-v6 --root NEW_MONITOR_V4_V6_ROOT
python3 -BS tests/network/isolated_prefix.py --network-test-bin NETWORK_LIB_TEST_BIN --gate PRIVATE_UDP_GATE --change native-dual --case monitor-v6-v4 --root NEW_MONITOR_V6_V4_ROOT
python3 -BS tests/network/isolated_prefix.py --network-test-bin NETWORK_LIB_TEST_BIN --gate PRIVATE_UDP_GATE --change native-dual --case monitor-relay --root NEW_MONITOR_RELAY_ROOT
```

Retain all six dual results separately, including the original compound-loss red
samples. These new scopes prove monitored original-stream recovery if they pass;
they do not complete the stricter target-IP migration obligation or NAT64.
