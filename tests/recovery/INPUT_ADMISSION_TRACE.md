# First-input admission: bounded QA collection

No latency fix is justified by the current evidence alone. This branch adds
observations only, retaining all authorization, deadline, durable publication
and no-replay behavior. No fallback or matrix fixture is changed.

## What the existing sample establishes

Source baseline: `4863f51a5`. Evidence:
`readystage6/readystage6/logs/matrix-1/retired-ip-dual-udp/input-preparation.json`
under `evidence/rebuild-20261229/resume-0431`.

- WriteOffer client_reply_sent: 7474.609 ms (RuntimeGate clock).
- Input admitted: 10158.252 ms: a 2683.643 ms interval.
- Input node reply: 10266.563 ms, unknown: local Runtime round trip 107.850 ms.
- Client input elapsed: 4651.277 ms, with fault_installed=false.

RuntimeGate is between the terminal gateway and Runtime, not the remote client.
Its client_reply_sent does **not** mean WriteReady reached the remote client.
The gap includes server recheck_preflight and post-operation authorization,
client authorization/transport, and the next server authorization/session lock.
The clocks in the two observation lists have different origins; do not subtract
them without a recorded common anchor.

WriteOffer's nonce has no elapsed-time TTL. This peer path uses legacy local
Input, not InputOffered, and forwards the executor sequence rather than nonce.
Grant::allows checks identity/scope/write capability, not a grant TTL. Writer
views and connection leases do expire (300 seconds); request deadlines remain
at most five seconds. No sample establishes expiration as the delay source.

Each PrivateStore::identity reads identity.key and identity.id; authorize also
reads peers.json. read_bytes revalidates the private root and opened record.
terminal_lock checks peers.json before opening its lock, and dispatch and
response checks read authorization again. These protect revocation and file
ownership; repeated reads alone do not establish NFS slowness. We have no
per-read or filesystem-type measurement for the failing run.

Host ingress waits only 10 ms for the writer, then returns the original unknown
receipt without replay. The writer checks scope, durably saves highwater and
pending receipt, checks scope/control again, writes the PTY, and durably saves
delivered. Each Unix save syncs file and containing directory. Thus unknown
can be a normal in-flight durable publication, without network failure.

## Build and collect (isolated remote QA only)

Add `khor-protocol/qa-input-trace` to the existing locked QA build's feature
selection, and explicitly select `-p khor-protocol` if needed. Build CLI/gateway,
Node and session-host with the same feature enabled. Ordinary builds need no
change. The feature is off by default; its disabled macros discard arguments
and future wrappers, so no tracing calls or classifiers run on hot paths.

Set `KHOR_QA_INPUT_TRACE=1` on the isolated fixture launcher before starting
Node, gateway and client. Any other value or missing setting disables output.
Do not enable this for installed/user sessions. Run one synthetic session and
one input; query its original receipt until settled using existing bounds.
Do not resend input or relax the fixture deadline to obtain a sample.

Host normally has stderr=null. Only the feature+environment opt-in changes its
stderr to inherit the owned Node stderr; stdout/stdin remain null. Consequently
writer observations go to the Node's process-N.stderr. Other observations go
to gateway and client process-N.stderr. In the existing fallback fixture all
children inherit the parent environment, including env dictionaries based on
os.environ. Node is the first launch (process-0.stderr); locate gateway/client
by the fixture's known child order. Its captured client stderr is drained by
LocalTrace and saved during finally. No fixture adaptation is required.

Each process emits at most 256 JSON lines, under 160 bytes each. The only fields
are fixed operation/event enums and a u64-clamped monotonic elapsed_us relative
to the process's first enabled trace. No IDs, request numbers, paths, addresses,
cookies, input, digests, grants, clock wall time, or error bodies are emitted.
The Host inherits its stderr sink, so existing non-trace Host errors may also
appear there; the exporter discards all non-schema records.

Export separate process logs with:

```sh
python3 tests/recovery/input_trace.py NODE_STDERR GATEWAY_STDERR CLIENT_STDERR > input-stages.json
```

Output labels streams by numeric argument index, never by filename. Reads are
bounded to 4096 chunks of at most 4097 characters per file; accepted events are
capped at 256. Invalid/extra fields, unknown enums and oversized records are
discarded. A full event budget or unmatched begin means incomplete evidence.
No parser output establishes a missing stage duration as zero.

## Interpreting one synthetic input

- Client write_ready client_reply is the actual remote receipt of WriteReady.
- Client input client_authorize begin/end measures local authorization. A second
  pair may occur inside client_send/client_reply because transport rechecks it.
- Server server_received is decoded/validated request arrival. server_lock
  includes lock acquisition, authorization reads and bounded lock retries.
- server_authorize covers dispatch's identity/policy/session/writer checks.
  The gap after server_lock and before server_authorize includes IO admission
  and blocking-executor scheduling.
- local begin/end includes node endpoint load and Runtime IPC. WriteReady
  additionally has preflight_recheck, and framed operations have response
  authorization checks before and after dispatch.
- Host writer_scope, highwater, pending, pty and delivered pairs distinguish
  scope checking, durable fences, PTY write and final durable receipt.
- Receipt uses the same server/client stages and preserves its original ID.

Compare durations **within each process stream only**. Never subtract client,
gateway and Host relative timestamps. Associate streams using the one-input
fixture schedule and existing RuntimeGate evidence; no wire identity is added.
The remaining unpaired network interval can guide the next test, but is not
proof of a transport fault or NFS delay. Diagnostic stderr writes have bounded
volume but can perturb timing; use an actively drained/file-backed owned sink.

## Checks

Local, source-only: `python3 tests/recovery/input_trace_test.py` checks bounded
schema, privacy filtering, valid durations, partial/reversed pairs and caps.
Source formatting and git diff checks are also run. No local Rust build,
remote login or native run is performed for this branch.

Coordinator's isolated build checks:

```sh
cargo test --locked -p khor-protocol input_trace
cargo test --locked -p khor-protocol --features qa-input-trace input_trace
cargo clippy --locked -p khor-protocol -p khor-host -p khor-node -p khor-session-host --all-targets --features khor-protocol/qa-input-trace,khor-host/peer-relay -- -D warnings
```

Rust regressions cover disabled argument evaluation (including the original
future expression), explicit runtime opt-in, fixed record schema and byte
bound, integer clamp, and the process event cap. Both feature configurations
must pass before independent dual-machine sampling.
