# Single Relay / NativeAuto without IP / sibling controls

This is an independent, opt-in **investigation fixture**, not a production
change, public-service test or replacement for the passing owned-pool PTY gate.
It starts at `107de327c`. Every actual red is retained; the collector returns
nonzero when any case is red. It does not redefine a failure as a passing gate.

## One independent execution command

On the authorized Linux build executor, build the existing network **library
unit-test** executable (not `relay_pool_cause`'s integration executable):

```sh
cargo test --locked --offline --features peer-relay -p khor-network --lib --no-run
python3 -B tests/network/single_relay_cause.py --test-bin EXACT_KHOR_NETWORK_UNIT_TEST_EXECUTABLE --tcp-scope EXISTING_OWNED_TCP_SCOPE_SO --root NEW_PRIVATE_ROOT
```

The sidecar is the existing `tests/network/tcp_scope.c` library. No new transport,
dependency, vendor patch, service, policy/default or system setting is added.
The driver never builds. Missing binary/library rejects before a root, socket,
write or subprocess. All four exact unit tests are ignored by default and
require this controller's loaded scope. An ignored-only or zero-match run is
not evidence. Each child has the existing five-second request budget and a
30-second collection watchdog; raw stdout/stderr stay inside its new private
case directory. Keep the exact source/lock/binary/sidecar identities.

## Isolation and production seam

The fixture reuses the existing test-only `NetworkConfig::native_auto_fixture`
for one literal `http://127.0.0.1:PORT` origin and the real
`DirectEndpoint::connect_address(NativeAuto)` / `OpenedConnection::exchange_until`
logic. It checks the actual stored device route is NativeAuto and the existing
non-pool probe eligibility is false. It does not modify either condition.

Only test Endpoint construction differs from production: one native RelayMap,
no IP transports, no lookup, disabled gateway portmapper and captive portal.
That deliberately isolates the no-IP-candidate application seam. It is not
proof about production NativeAuto's wildcard interface binding, direct-path
learning, public DNS, proxies or OS network changes. Native peer TLS still
checks the original generated identities; both Endpoints remain the originals.
No credential or grant is changed; there is no privileged Host or PTY here.
The synthetic framed read-only bodies are each submitted once, and target
counters expose duplicate dispatch as a red instead of replaying.

Before creating Relay/Endpoints, the child validates the fresh owner-only
scope's one-port ABI and its actually loaded sidecar via its own process maps.
It attempts one explicitly excluded **owned loopback receiver**, requiring the
sidecar's immediate EACCES refusal. The parent holds that receiver and requires
zero accepts. Thereafter only the owned Relay port can pass TCP connect; the
fixture has no UDP transport or gateway probe. Missing/unloaded/misconfigured
isolation refuses. Exactly one denied TCP attempt is the deliberate probe;
extra denied attempts, port80 or any excluded receiver accept stay red. The
kernel-selected port is reserved then released once; collision fails without
retry. No public destination or system-global interception is used.

## Fixed cases and interpretation

Every case creates a primary status connection and a distinct terminal-ALPN
sibling on the **same caller Endpoint, same target Endpoint and same peer**.
Both warm on the sole Relay. A real sibling stream is opened and partially
written before the fault. The primary read-only request is submitted once; the
target records its one dispatch and holds its response. Only then is the fault
introduced. The same original five-second absolute budget covers fault,
restoration, both original responses and their classification.

- `native_single_no_ip_healthy_sibling`: no fault; release the held primary
  response and finish the existing sibling stream. Both must actually reply,
  remain open and retain original ownership, with one dispatch each.
- `native_single_no_ip_restart_original`: stop the actual Relay application and
  its authenticated registrations, pause at most 300 ms within the original
  budget, then start it again on the same origin. The fixture retains only an
  owned clone of the listening socket allocation to avoid TIME_WAIT/rebind
  retries; during the gap no Relay application accepts/serves new requests.
  This models a Relay application/registration restart, not a refused TCP SYN,
  OS restart or blackhole. No Endpoint, RelayMap, origin, authorization or peer
  identity is replaced. A green requires real reauthentication (registration
  count increases), the original primary connection's actual reply and the
  original sibling stream's actual reply. Both share this Relay and may be
  interrupted during its outage: the fixture does **not** call the sibling
  healthy during the global carrier outage.
- `native_single_no_ip_primary_path_loss`: **unsupported / not tested** with
  locked iroh 1.7.0's public API. `Connection::paths()` and `PathList::get(id)`
  expose read-only snapshots; neither Connection nor public Path exposes a
  single-path close. Vendor's own `connection.rs` tests explicitly use its
  private inner noq connection, whose last-path close would also refuse. The
  fixture only inspects the original path, records `fault_status=unsupported`
  (or `path_missing`), finishes both original reads and preserves a nonzero
  status for an unexercised experiment. This is neither an actual path-loss
  failure nor a path-recovery success. No vendor API is added for operation.
- `native_single_no_ip_primary_connection_loss`: independently use public
  `Connection::close` only on the exact primary QUIC after its one dispatch.
  Complete and verify the already-open sibling stream on the original same
  Endpoint/peer. Primary closure remains a real primary red, with sibling
  outcome/open/ownership/counters recorded separately. It proves only whether
  that real primary-connection failure harms its sibling; it is not a
  single-path test or an old-primary-connection recovery proof. No replacement
  or replay is used.


There is no automatic/fresh application redial and no request-body resubmission.
The read is deliberately dispatched before the carrier intervention, so a late
reply must recover the old pending stream; a new connection cannot stand in.
The target holds the response only to make causal order explicit. This is not a
claim that application silence itself proves transport loss. The existing
recovery code still owns all quiet/probe/native-guard and permission decisions.

## Machine evidence and next decision

`result.json` retains actual child exit codes, collection failures, explicit
`execution=unsupported` for the unavailable single-path experiment, each fixed
primary/sibling outcome, actual dispatch counts, fault acceptance, both original
connection-open flags, owner preservation, actual NativeAuto route, source
eligibility, fresh-probe attempt count, registrations before/after, cleanup and
at most 64 fixed stages on a monotonic clock. Per-case and total elapsed time
are scalar monotonic observations. Bodies, IDs, paths, ports, keys and private
error reasons are excluded from exported records. Cleanup releases held replies
only after classification, marks that phase, closes the two Endpoints and
Relay, aborts/joins owned server tasks, and releases the retained listener.
Timeout or missing cleanup record is unknown/red, never inferred clean.

A `primary=deadline` with `sibling=reply`, preserved sibling/owner and one sibling
dispatch is useful partial isolation evidence while the overall test stays red.
`probe_eligible=false` is the real eligibility function's result, **not** proof
that a probe was attempted. `probe_attempts=0` is separately read from actual
recovery state. The existing private business failure stderr can distinguish
unavailable/not-attempted from a genuine transport observation. No public
availability conclusion follows. PTY Input/receipt/effect fields explicitly say
`not_exercised`; the existing owned-pool real PTY driver remains independent.

Before proposing production changes, inspect these stages: did old registrations
actually stop and reauthenticate, did the one primary dispatch precede the
fault, did its old stream reply in five seconds, and did the distinct sibling
remain open/reply? A same-origin reconnect miss is not evidence that another
Relay should be authorized. The smallest possible follow-up, **only after
results and separate design approval**, is a bounded non-pool NativeAuto fresh
transport observation using its already approved sole origin and original
Endpoint/peer/deadline. That observation alone cannot invent an alternative
path or justify forced single-source failover; a transport-closed old QUIC may
require existing read-only/receipt-only reconciliation rather than old-connection
repair. Force/disabled/defaults and unknown/permission decisions must remain
unchanged. No such product change is made in this fixture.

Still missing: production-bound single-source NativeAuto with learned direct IP,
real single-source PTY/authorization/receipt under loss, public/WAN/OS failure,
healthy sibling on a genuinely independent carrier while another fails, and
three/four-source pool faults. Defer those until this controlled slice is read.

Local source-only controls:

```sh
python3 -B tests/network/single_relay_cause_test.py
python3 -B tests/network/single_relay_cause.py --help
rustfmt --check --edition 2024 crates/network/src/p2p/recovery_tests.rs crates/network/src/p2p/recovery_tests/single_relay_cause.rs
```

No Rust build, real fixture execution or remote operation is claimed on MacLab.


The follow-up API correction is independent of `f8d534720`: that original commit
remains inspectable, but it could not compile because it accidentally used a
private noq-style `connection.path(...).close()` on public iroh. The correction
uses only locked public snapshots plus a separately named public connection-close
control. No actual single-path loss is claimed by either the unsupported case's
successful baseline reads or its nonzero overall status. The Relay restart case
remains the separate actual carrier interruption; inspect its `relay_stop_begin`,
`relay_stopped`, `same_origin_restarted` and original-budget timestamps.


`phase_times` separates `relay_stop_ms` (shutdown start to confirmed stop),
`relay_application_gap_ms` (confirmed stop to same-origin application restarted),
original primary request time, sibling completion from the original budget,
and the separate public primary-connection close time. Stop-to-reply fields
exist only for an actual reply, not a deadline/error; missing/unsupported phases
are null, never zero-duration inferred outages. The registration counter checks
real reauthentication but does not timestamp its exact completion. These are
same-clock observations only; no wait, timeout or new action is added.

The separate fixed `--suite pool-siblings` extends the shared test-only Endpoint,
preflight and exchange helpers to three/four approved sources; see
`POOL_SIBLINGS.md`. It never silently replaces the default single-source matrix.
The optional pool-route observation switch is accepted only for that pool suite.
