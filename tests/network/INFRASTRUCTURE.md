# G4: explicit owned infrastructure policy

The force source provides an on/off contract for one explicitly chosen Relay.
The separately selected native pool is bounded to two through four sources; its
real fault-recovery acceptance remains independent. Existing
`relay_only`, `auto_direct_relay`, public constructors, defaults, mobile entry
points, trust and forwarding permissions keep their current behavior.

A new private `network.json` can contain:

```json
{
  "mode": "infrastructure_v1",
  "enabled": true,
  "source": {
    "kind": "self_hosted_relay",
    "selection": "force",
    "relay_url": "https://relay.example/",
    "token_file": "relay.token"
  }
}
```

The version is part of the mode tag; `enabled`, source kind and selection are
required. The single-source kind accepts only `force`; the distinct pool kind
accepts only `automatic`. An unknown version/field, preferred selection, mDNS,
publishing or discovery option
is rejected, even if a hypothetical option says false. No dormant capabilities
are admitted. `self_hosted_relay` is an explicit operator choice, not evidence of
who administers the server. Tokens and optional custom `ca_file` remain private
single sibling files; they are not included in URLs, exports or Debug output.
The existing origin/TLS/permission/size validation is reused.

Setting `enabled` to false retains the selected origin and credential filenames
but does not read those auxiliary files or construct a Relay transport. Retained
URLs and filename shapes are still validated. On the next configuration load,
the effective mode is `direct_private`: only an explicit unicast IP bind/hint is
accepted. It adds no lookup, publisher, mDNS, QAD, public Relay or fallback.
Enabling again loads the original credentials and forces that sole Relay; missing
credentials or an unavailable Relay fails instead of finding another source.

Configuration remains a startup/reopen operation. Editing a file does not claim
to revoke an already running immutable Endpoint. Close the old owner and reopen
with the new configuration; the real conformance driver checks that lifecycle.
Pairing/resource revocation remains independent and is checked on existing and
new business requests. This change does not grant a middle device forwarding,
terminal, file, export or network-exit rights.

The Rust control
`p2p::policy::qad_tests::infrastructure_v1_controls_one_retained_source_without_reading_disabled_credentials`
checks disabled credentials are not read, enabling requires them, exact existing
strict-source enforcement, provenance/owner boundaries, and malformed/unsupported
configuration rejection. Source-only development runs rustfmt/diff checks; the
Rust control still requires independent compiled acceptance.

On the independent build executor, select the exact Rust control (and require
one executed test, not a zero-match success):

```sh
cargo test --locked --features peer-relay -p khor-network p2p::policy::qad_tests::infrastructure_v1_controls_one_retained_source_without_reading_disabled_credentials -- --exact
```


V1 enabled Relay sources additionally use iroh's system-configured DNS resolver
with `FallbackMode::Never`: the application adds no public DNS fallback. Existing
legacy/private/public modes retain their previous DNS behavior. This restriction
is part of configuration equality, so a legacy endpoint cannot be reused for V1;
reloading the same V1 source has equal policy but a different owner instance.
This is not a claim that the operating system resolves privately: its selected
DNS servers, caches, enterprise forwarding and encrypted-DNS configuration remain
OS policy. Literal-loopback fixtures do not exercise or capture that resolver
traffic, and disabling this source is not a system DNS/firewall change.

## Local real conformance and observations

The existing Relay driver accepts an explicit QA-only selection:

```sh
python3 -B tests/relay/verify.py PEER NODE HOST PRIVATE_RELAY NEW_PRIVATE_ROOT --infrastructure-v1
```

The V1 real driver requires the reviewed `bf90c72da` isolated-cleanup integration
(including `5776e1b37` and `447e8a15a`, with the corrected protocol ID grammar).
This branch does not copy that helper or bring in unrelated recovery changes.
Missing/incompatible cleanup rejects before directory creation, writes or product
processes. The original legacy invocation does not import or require it.

Use the existing `khor-cli` `peer-relay` build, `khor-node`, `khor-session-host`,
and `khor-network --features p2p --example private-relay`; no new dependency or
feature is needed. The command never builds or starts installed services. The
legacy invocation remains available and unchanged. The V1 invocation applies the
new schema to all original HTTP/verified-HTTPS, token/TLS/V3, proxy/redirect,
real PTY/receipt/guest/revocation and recovery cases, with their original
assertions and deadlines. It does not replace those cases with a status-only test.

An additional same-identity source-switch case explicitly closes the old Relay
endpoint, waits for zero active registrations, disables the retained source and
moves its synthetic token away. Opening with the Relay placeholder must fail;
opening with an explicit private IP must still complete authenticated business.
Revocation still denies that business. No new Relay registration or connection
to the owned proxy trap is allowed while disabled. Re-enabling with the token
still absent must fail; explicitly restoring it then re-enabling must recover
strict Relay operation, followed by zero active registrations on close.

Only literal loopback services and fresh owner-only stores are used. For this
opt-in run, child proxy environment is cleared except when a case deliberately
points it to an owned loopback trap. Trap counters now count TCP accept, including
an incomplete HTTP handshake. The result retains fixed case names, transport
policy diagnostics and scalar switch/registration observations; it does not emit
tokens. Original stderr is kept only beneath the new private run directory.
Both V1 PTY runtimes register their original Create before dispatch and use the
existing isolated-runtime cleanup, including uncertain creation. Their private
`runtime/fixture-cleanup.json` receipts are required before publishing success.

This observes the named self-owned receivers and the actual selected transport;
it is not a process-wide packet capture, an audit of OS DNS/proxy configuration,
a public service test, an advertised-address ACL proof, a multi-Relay failover
result, or a mobile power measurement. A raw HTTP success is not Relay admission.
The Mac source checkout runs only these lightweight controls, not product binaries:

```sh
python3 -B tests/relay/infra_policy_test.py
```

## Explicit native Relay pool

The existing `self_hosted_relay` force choice remains strict. A separately
selected source has this concrete schema:

```json
{"mode":"infrastructure_v1","enabled":true,"source":{
  "kind":"self_hosted_auto_pool","selection":"automatic","relays":[
    {"relay_url":"https://one.example/","token_file":"one.token"},
    {"relay_url":"https://two.example/","token_file":"two.token"}]}}
```

Exactly two through four distinct normalized origins are accepted. Each token
is stored in its own RelayConfig and used only for that origin. Upstream binds
TLS roots to the entire Endpoint: all entries must therefore use default roots,
or declare byte-identical custom roots. Custom/default mixtures and different
custom roots are rejected before Endpoint creation; roots are never merged.
Disabled entries validate origins and sibling names without reading credentials
or roots. Reopening always creates a distinct owner; equality includes the full
pool, token material, trust and list order. List order provides only the local
finite `configured_relay_index` diagnostic, not a selection preference.

The pool uses one native Endpoint and a single RelayMap. It installs no lookup
(including MemoryLookup), publisher, mDNS or public resolver. Before-connect hooks
reject initial unapproved Relay addresses before packets. Every explicit hint,
recovery and peer-relay second leg uses the entire same allow set; post-handshake
checks retain that set. Native direct paths remain permitted; this is an
infrastructure-origin restriction, not a peer-IP firewall. Public/default and
legacy modes keep their prior behavior. No new dependency is used. The narrowly
opted-in native report/path-preparation repair has ordered registered iroh
patches; see `RELAY_POOL_CAUSE.md` for passing gates and preserved red controls.

The pool uses upstream's existing automatic selection among those
allowed entries. It must not claim H's preferred/successor/fallback/dwell behavior:
current1.7 `NetReportConfig` does not expose those H-specific fields, and list
order is not their implementation. A later explicit preference is advisory only
after reachability evidence; force remains strict. Blindly removing a healthy
Relay to simulate preference is not an acceptable substitute. Report any needed
small upstream policy hook before implementing it.

Before any discovered/advertised URL enters transport, apply the actual allowed
set and test forbidden receivers for zero accepts. `RelayMap::Custom` is not an
access ACL, `FilteredAddressLookup` filters publishing only, and post-handshake
`check_connection` cannot prove no forbidden connection happened. Preserve the
historical three rounds and separate20s publication/30s whole-domain/15s cold
lookup/2s payload/8s all-registries-down controls when those behaviors are wired.
A warm connection needing no registry is distinct from a new cold client's lookup.

## Controlled Pkarr HTTP reuse seam (proposal only)

The existing iroh dependency already has Pkarr Publisher/Resolver and DNS lookup;
no protocol or signature parser needs rewriting. However its current builders
construct a private reqwest client without exposing the policy needed to reject
cross-origin redirects and implicit proxy inheritance. Filtering a returned
record is too late to prevent such an HTTP request. Therefore this slice creates
no Pkarr/DNS lookup or publisher and accepts no inert discovery option.

A minimal upstream proposal is a controlled HTTP-client override on the existing
Publisher/Resolver builders, with existing defaults preserved when absent. Khor
would provide the ordinary reqwest client with redirects disabled, implicit proxy
inheritance disabled, explicit TLS roots and the approved system-only resolver.
It would continue to use upstream signing, verification, packet parsing and
lifecycle. This would require separately approving a direct declaration of the
already-locked reqwest dependency plus the small upstream API seam; neither is
changed here. No Pkarr/DNS/HTTP vendor adaptation is made.

Only after that seam passes local redirect/proxy/wrong-root traps should an
explicit self-hosted registry be added. Read permission adds the resolver only;
write permission adds a Relay-only publisher only on the primary owner, never on
a temporary recovery endpoint. Public n0/Khor discovery and direct-IP publication
remain absent unless separately implemented and explicitly selected. mDNS needs
its own compatible optional dependency and before-bind/expiry/close checks; it is
not implied by self-hosted or by public infrastructure being disabled. Portable
signed-profile import additionally needs an approved signer and durable revision
anti-rollback; a valid signature never grants pairing or resource access.


## Exact-origin probe boundary

Enabled V1 sources disable upstream captive-portal detection, which derives
`http://HOST/generate_204` and can touch port80 even when the only configured
Relay origin uses another scheme/port. Configured-origin HTTPS probes remain
on; all legacy/default/public modes retain their original settings. This uses
the public NetReportConfig API without changing vendor or dependencies.
The exact Rust control is
`p2p::policy::qad_tests::explicit_v1_source_keeps_origin_probes_but_never_adds_port_eighty`.
This control is separate from observing connection attempts; no Relay traffic
was run on the source-only Mac.


## G4 native pool contract (opt-in, Linux only)

`tests/network/relay_pool.py` is an independent contract for the explicit native
`self_hosted_auto_pool` source, not part of an existing CI gate. A parser error
or a zero-match compiled control is failure, not pool acceptance. It
keeps the original five-second request budget, uses one original Shell and one
Input effect, queries only the original receipt, then removes the actually
selected Relay and requires one Read to recover without changing target. It
also checks a bad approved redirecting entry, an owned forbidden receiver,
withdrawal, disabled credentials and zero registrations on owner close. Neither
UDP suppression nor a reconnected status alone counts as usable recovery.

Prepare on the independent Linux executor (never from the source-only Mac):

```sh
cc -shared -fPIC -O2 -std=c11 tests/network/tcp_scope.c -ldl -o /private/run/tcp-scope.so
cc -shared -fPIC -O2 tests/recovery/udp_gate.c -ldl -o /private/run/udp-gate.so
python3 -B tests/network/relay_pool.py --peer PEER --node NODE --host HOST --relay PRIVATE_RELAY --tcp-scope /private/run/tcp-scope.so --udp-gate /private/run/udp-gate.so --root NEW_PRIVATE_ROOT
```

Use the existing `peer-relay` CLI, Node, Host and `p2p` private-relay example.
The compiled interposer is QA-only, loaded only into tracked child processes.
It permits TCP only to the newly owned IPv4 loopback Relay/IPC ports, counts
attempts before rejecting them, and requires zero denied attempts for candidate
success. A denied forbidden attempt therefore fails rather than masquerading as
compliance. A Python calibration and the old native automatic captive-portal
probe are positive observer controls; their deliberate blocked port80 attempt
is reported separately. Direct UDP is suppressed with the existing owned gate,
and its dropped counter must change. The counters do not prove OS-wide DNS,
other protocols, other processes, TLS root isolation or an Internet deployment.
Original child stderr stays private; exported results contain only fixed phases,
case names and scalar counters. Missing libraries, non-Linux hosts or a reused
root fail before product processes.

Source-only lightweight checks:

```sh
python3 -B tests/network/tcp_scope_test.py
python3 -B tests/network/relay_pool.py --help
```

The compiled policy control must execute exactly one test:

```sh
cargo test --locked --features peer-relay -p khor-network p2p::policy::qad_tests::infrastructure_pool_is_bounded_closed_and_keeps_per_origin_auth -- --exact
```

It covers bounds, duplicate/unknown options, closed pre-connect hints, per-origin
tokens, root-mixture rejection, repeated-load owner isolation and disabled reads.
The HTTP real fixture does not prove a custom TLS deployment. Existing V1 verified
HTTPS/wrong-root cases remain required. The selected-Relay-loss Read is deliberately
strict: current upstream does not expose an immediate full-netreport request on
home loss. If it misses the original five-second budget, retain that failure as
an upstream recovery limitation; do not fake an OS network-change event, remove a
healthy source, replay Input or lengthen the budget. Neither the Mac static checks
nor this implementation claim that independent real acceptance has passed.

## Controlled original-connection recovery

The explicit pool now opts into the reviewed native
[pool recovery adaptation](../../docs/architecture/evidence/p24/relay-pool-recovery.md).
It requests a non-major full report on a real established-home loss and lets
existing bounded per-connection preparation validate another known allowed Relay.
Single-force, disabled and legacy/default modes keep that capability off. No
source is automatically removed, no Endpoint is replaced and no Input is replayed.
The original five-second real PTY contract remains the acceptance target; prior
explicit-withdrawal native controls cannot substitute for it.

### Real pool failure timeline

`relay_pool.py` now reuses `tests/peer-relay/local_trace.py`'s bounded stderr
reader for only its owned controller and target children. Existing callers of
that reader are unchanged: its optional observation callback defaults to none.
The run result contains `network_observation` with at most 128 fixed-schema
records, a shared local monotonic ingestion clock, each role's private-stderr
byte offset, and markers around the selected-source-loss Read, first fixture
failure and cleanup. It exports only fixed business failure/probe/report/native
guard enums, booleans and bounded counts. Error text, bytes, credentials,
identities, addresses and paths are not exported. The original raw child stderr
filenames remain within the new private run root and are written after child
exit. No extra diagnostic drain/wait, business retry, input or timing allowance
is introduced.

Interpret order within each role by stderr offset; cross-role timestamps are
local reader ingestion times, not synchronized remote execution times. Every
record labels `after_failure` and `during_cleanup`, so a cleanup-induced error
cannot silently become the original cause. `failure_evidence=not_observed`
means unknown, not that the recovery guard was never attempted. Overflow,
invalid known enums and collection failures fail the diagnostic evidence
separately in `diagnostic_errors`; original business failure and
`cleanup_errors` remain separate. Successful preparation/report is never an
acceptance override: the unchanged real reply, original receipt, unique effect,
revocation and allow-list assertions still decide success.

Run the same previously documented real-pool command with a new private root;
no new binary feature or process privilege is required for this test-only
observation. Lightweight controls (owned local pipes, no product process):

```sh
python3 -B tests/network/pool_observation_test.py
python3 -B tests/peer-relay/local_trace.py
python3 -B tests/network/relay_pool_cause_test.py
```


### Repeatable pool pass and machine-readable business proof

The fixed native positive gate and retained ten-case investigation are documented
in `RELAY_POOL_CAUSE.md`. Native success alone does not prove G4's PTY slice.
Keep the existing real-pool driver, all original cases/deadlines, and three
independent run roots. The real driver additionally records `total_elapsed_ms`,
`timing.input_and_effect_ms` and `timing.failover_read_ms`; unavailable timings
remain null on failure. They are elapsed observations, not changed budgets.

`business_evidence` records only fixed flags/counts after the actual checks:
one effect-producing Input submission, delivered original receipt before and
after the fault, original generation/digest match after the fault, exactly one
expected Shell effect, original session/Shell binding at attachment, the real
post-fault Read and both revocation refusals. The original request number,
generation, digest, Shell PID and effect bytes are never exported. Reconciliation
continues to query only that original receipt, never resubmit Input. The denied
post-revocation Input is a separate negative control and must add no effect.
`exact_effect_count=1` is established by exact equality with the owned expected
effect file, not by counting arbitrary output. The attachment binding flag is
not a continuous process-liveness or post-fault process snapshot claim.

A real pass validates the complete fixed proof and retains child count/reaped
count and `fixture_confirmed` under `cleanup_evidence`. Business, cleanup and
diagnostic errors remain separate. Missing/false proof is never filled from a
raw native gate or prior run. New fields still require independent execution;
the earlier executor's `pool27b` three successes used the prior report schema.

### Independent three- and four-source real PTY groups

`relay_pool.py --sources {2,3,4}` freezes the source count before any fixture
starts; the default remains two. Each invocation owns exactly one fresh pool
and one private result. Run three and four as separate groups/roots, retaining
three independent rounds per group. Never reuse a root or continue one round's
PTY/Input in another group. Existing binaries/features and sidecars suffice;
this parameter is a test workload selection, not product policy.

```sh
python3 -B tests/network/relay_pool.py --peer PEER --node NODE --host HOST --relay PRIVATE_RELAY --tcp-scope TCP_SCOPE_SO --udp-gate UDP_GATE_SO --sources 3 --root NEW_PRIVATE_THREE_SOURCE_ROOT
python3 -B tests/network/relay_pool.py --peer PEER --node NODE --host HOST --relay PRIVATE_RELAY --tcp-scope TCP_SCOPE_SO --udp-gate UDP_GATE_SO --sources 4 --root NEW_PRIVATE_FOUR_SOURCE_ROOT
```

Every original case remains: strict one-source force, only the explicitly
selected approved pool, exercised bad approved entry/forbidden redirect trap,
original authorized Shell/Input/receipt/effect, actual selected-source process
stop and one original Read in five seconds, original receipt/generation/digest,
revocation, disabled missing credentials/no infrastructure, UDP suppression and
cleanup. Force additionally requires every other owned receiver idle. The bad
entry group retains the selected pool size and permits any actually selected
healthy approved member. After the real selected-source failure, success must
select an actual different still-approved source; it does not assume a preset
successor or list priority. Check all surviving receivers for wrong credentials
and final zero registrations. No source is dynamically removed/replaced, no
request is repeated and no deadline is extended.

`pool_policy` records only source count, finite actual before/after indices,
force-other-receivers-idle and disabled-no-network flags. A fixture's list order
is not a product preference. Actual PTY receipt/effect and timing fields remain
separate. This driver has one controller connection; it does not by itself prove
same-Endpoint siblings. The separate transport-only sibling fixture must supply
that evidence without being represented as another PTY in this exact process.

### Optional original-CLI pool route indices

The preserved three-source `pool28s3/run1` red has an accepted native path report
around 1.793 seconds but no original Read reply by 5.002 seconds, with exactly
one original effect. Other rounds do not erase it. Its old report contains no
server home/path indices, so different endpoint homes or asymmetric original
connection selection cannot be inferred from it.

Add `--observe-pool-routes` to the **same** real PTY command in a separate fresh
root. The test passes existing `--observe-network` to its original CLI children;
network-layer observations cover both incoming and outgoing authenticated pool
connections without touching Host/terminal modules. Without this option the
new observer is not allocated or started. Force, disabled and non-pool modes
never start it, even if existing discovery diagnostics is on. No product source
selection, request, permission, preparation, native guard, retry or timeout is
changed by observation. Compare independent observed/unobserved groups under
the original gates; an observed run is not a replacement for its earlier red.

Only local finite metadata is emitted to stderr: connected-home source indices,
original connection side, status/terminal protocol class, a bounded local slot
zero-to-three (never a native ID), actual path local/remote source indices,
selected/closed flags and native STREAM/UDP receive counters. IP paths expose
only their kind, never addresses. Unknown origins map to null, never a URL.
Home and connection observations share a per-Endpoint monotonic origin; compare
across processes using the controller's common ingestion timeline, not by
subtracting independent process clocks. Different local homes alone are legal;
compare the actual original connection's selected validated routes and receive
progress on both sides before concluding a return-path problem.

Each Endpoint has at most four weak connection observers, 24 shared records and
a 30-second horizon. Read-only snapshots are checked at most every 100 ms;
only route/selection/closure changes are emitted, with counters at that snapshot.
Home updates use the existing public watcher. Native weak handles are upgraded
briefly and dropped before any await, so no observation task retains Endpoint
or Connection ownership, opens a stream, sends a ping or keeps close-on-drop
alive. A limit marker or overflow marks `route_limited`: missing later evidence
is unknown, not successful recovery. The normal result still independently
reports actual business/cleanup outcomes. Schema errors remain diagnostic
failures. Raw stderr remains private; exported `network_observation` validates
only this fixed whitelist. This observes route changes, not every packet or an
exact internal selection/registration timestamp.

The independent same-Endpoint, two-original-stream experiment for three/four
sources is `POOL_SIBLINGS.md`. Its fixed suite reuses the library-test fixture;
it is transport-only and must accompany, not replace, the independently grouped
real PTY commands above. In particular, the preserved three-source real PTY red
is still a blocking result pending actual route/progress evidence.

Observer follow-up: identical exported home index/connected states are deduplicated
(the watcher's internal retry/error counters are not being counted). Connection
snapshots also have at most four fixed elapsed checkpoints at 2/5/10/20 seconds,
inside the same 24-record shared budget and 30-second horizon. `checkpoint=true`
labels a timed read, not a route transition. This retains native progress counters
when a selected path stays unchanged through a business timeout; no packet or
probe is sent. Actual timestamps are reported if scheduler delay crosses a
checkpoint; no nominal timestamp is fabricated. Older records without this field
remain readable. Missing/limited snapshots stay unknown.
