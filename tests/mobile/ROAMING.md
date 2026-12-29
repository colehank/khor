# Mobile G4/G6/G7 system-network bridge and acceptance

This increment closes the platform-notification gap for the explicitly selected
mobile connection. It is not completion of all G4/G6/G7 gates in
[network-inheritance](../../docs/architecture/network-inheritance.md). It changes
no relay origin, discovery policy, identity, grant, request number, timeout,
proxy setting or private configuration. Native-auto, explicit-IP automatic,
strict relay-only and direct mode retain their separate route restrictions.

## Source evidence and implementation

Locked iroh 1.7's `Endpoint::network_change` explicitly identifies Android Java
as a required external source. `netwatch 0.20.3`'s Android RouteMonitor is a no-op;
iOS is in its BSD AF_ROUTE backend. Previously Android listened only for
available/lost Network identities, and both platforms updated application
recovery without calling the native interface. Same-Network address/route
changes could therefore be missed on Android. Repeating an interface type is
not proof that the addresses or underlying network stayed the same.

The additive `khor_transport_network_changed()` ABI v1 function publishes a
metadata-free watch hint. It does not take a client lock, touch disk, dial,
refresh a business request or authorize anything. Only mobile configurations
opt in; ordinary shared-library callers retain the no-listener default.
Subscribers are installed before bind completes, so events adjacent to bind
cannot disappear before attach. Bursts occupy one watch slot, not an unbounded
queue. Each existing primary/isolated owner holds its registration; the worker
holds only a weak target while waiting. Close/retirement/Drop aborts it. A
cancelled in-flight notification releases its temporary strong reference.
No receiver creates another Endpoint or same-identity Relay registration.

Listener counts follow the existing mobile admission and isolation budgets:
at most eight admitted primary operations/handles, each with its existing
bounded isolation capacity (four). This is not a new diagnostic watch service,
and does not alter or claim the separate G7 diagnostic watch≤8 gate. There is
no new idle timer, retry loop, periodic RPC or probing state machine. Native
netwatch still owns debounce/state comparison and iroh owns rebind/Relay health
checks/QUIC migration. An unchanged AF_ROUTE/NWPath hint is discarded by native
state equality rather than causing an additional application recovery.

Android uses the existing default-network callback. LinkProperties snapshots
are compared structurally, including IPv4/IPv6 addresses and routes. Capability
callbacks project only transport types through VPN; signal strength, bandwidth
and unrelated capability flags cannot repeatedly notify. Duplicate snapshots
are rejected before posting a notification to the main Handler. Available/lost update the callback-side identity before posting UI work, so
adjacent first LinkProperties/capabilities cannot be discarded against the old
identity. The UI rechecks that identity and skips superseded availability/loss
or hint Runnables. Each foreground registration captures an immutable window;
pause unregisters it, so even a callback delivered after a subsequent resume
still carries the old ticket. Pause/destroy clears retained snapshots. Resume reads the default Network before and after registration. A callback-side
revision prevents the second query from overwriting a newer callback identity
or its first metadata; without a callback, the second query closes the
query/registration gap. It then emits one native hint. Registration failure
retires the window before best-effort unregister and reports observation as
unavailable. The callback holds the Activity weakly; an unregister failure
cannot restore the old ticket or prevent binding teardown. Snapshots are local memory only, never serialized or logged.

On iOS the existing TaskListController NWPathMonitor emits a native hint after
its foreground/current-monitor guard, including the first snapshot after
resume. No new monitor or business recovery is added. The existing terminal
path/retry/binding checks remain; old/cancelled monitor callbacks are rejected.
This supplements AF_ROUTE without inferring connectivity from policy or RTT.

All directory Preview/Catalog/Review, Task, terminal and file transports obtain
the opt-in configuration through the same mobile boundary, including short
in-flight transports and existing isolated recovery owners. In-flight native
FFI work can finish after UIKit/Activity cancellation under its original
operation bounds; old replies remain fenced and its existing teardown then
releases the registration. The event bridge neither cancels that work early nor
uses its uncertain outcome to replay an Input/Submit/Revise/Start operation.

## Isolated build-host controls

MacLab does not run these builds, Java fixtures or devices.

```sh
cargo test --locked --offline -p khor-network --features p2p --lib
cargo test --locked --offline -p khor-network --features peer-relay --lib
cargo test --locked --offline -p khor-mobile-transport --features p2p --lib
bash apps/mobile/android/ci/network_change.sh "$RUNNER_TEMP/network-change-controls"
bash apps/mobile/ios/build.sh remote-test
```

The shared tests check no idle callback, a 1000-event burst coalescing, a signal
between subscribe/attach, immediate Drop and cancellation while a notification
is in flight. Their release acknowledgments are bounded; no missing cleanup may
hang indefinitely. A real local strict-relay fixture requires delivery of the
native hint, zero IP sockets, the same business bytes, no extra registration or
isolated carrier, and weak target release after closing. It uses no public
endpoint. These controls do not simulate a successful physical network switch.

The Android pure fixture checks duplicate snapshots/transports, same-Network
family/route differences, repeated same-type networks and stale foreground
windows. It is included by the existing app packaging path; it issues no ADB or
network commands. Existing hosted native/remote/workbench and iOS enrollment,
Task/approval/remote controls remain required. iOS RemoteTests already checks
repeated path changes while reconnecting, retry-budget recovery, original input
counts and loss of authority. None of those mock callbacks is a G6 real-device
result. The #166 reference-copy and system-IME scripts/gates are unchanged.

## Real G4/G6/G7 mobile subset

Use an owned lab device and independently paired executor with the already
authorized HTTPS origin. Follow [explicit network selection](NODEID_AUTO.md).
Do not change a user's system configuration or contact a default public relay.
Freeze source/build, platform, topology and existing acceptance deadlines before
the run. Use the same fixture load and original operation numbers throughout.

| Scenario | Required actual evidence / negative control |
| --- | --- |
| 5G→Wi-Fi→5G, then another Wi-Fi | Real OS transition, actual authenticated directory/Task/terminal response, preserved executor and selected policy; a repeated interface type must not hide a new network. |
| IPv4-only change, IPv6-only change, dual change | Lab-controlled addresses/prefixes really change independently; distinguish an emitted hint from a validated path and first successful application response. NAT64 remains a separate actual topology item. |
| VPN/TUN or multiple interfaces | Record actual route/source-path evidence from the existing controlled lab; no address/route guessed from transport labels. Signal strength alone must not create application requests or new registrations. |
| Background, switch, resume | No new callback-driven business operation while inactive; first foreground native snapshot rechecks current state. Existing queued input clears, unknown input uses its original receipt, and stale output cannot restore control. |
| Grant withdrawn during switch | Original host/resource/generation/binding checks still deny access. No alternate peer, origin, executor or automatic downgrade is permitted. |
| Strict relay-only | Same origin throughout, actual relay business delivery after network recovery, zero IP transports; a hint cannot enable native-auto. |
| Cancel/replace/close adjacent to event | Old callback windows and old bindings stay retired, old native subscribers release after teardown, and current siblings are not shut down by observer ownership. |
| Quiet foreground / inactive interval | Record a complete, clocked connection/traffic set using the existing lab observer, not an absent trace. No periodic business calls are introduced. A missing observer is “unmeasured”, never proof of silence or energy cost. |

Do not replay a write to make the experiment green or extend the business
budget. A path label is not first-packet timing. Record actual first successful
response separately from configured mode and from native candidate/path
observations. Same-NodeID/same-ALPN views may share the failed QUIC carrier; their
existing interruption/recovery boundary remains. The primary registration is
repaired by iroh or fails within the original budget, without a new registered
backup. Unsupported topology, missing clock/capture and preparation failure
remain unverified, distinct from product failure and successful coverage.

Public reports contain source/feature/platform, fixed mode/path labels and
bounded timings/counts only; exclude IPs, interface addresses, Relay domains,
NodeIDs, authorization material, payloads and terminal/file text. The same VPN Network can conceal a same-type physical underlay change when its
overlay LinkProperties and visible transport set do not change. Android 16's
`NetworkCapabilities.getUnderlyingNetworks` is a hidden SystemApi and is
redacted for ordinary apps; this bridge does not reflect into it or add
privileged permissions. That case remains unobservable here and relies on real
business failure/foreground recovery. No extra physical-network observer is
registered in this increment. No actual G4/G6/G7 physical-device result is
claimed by this source-only increment.
