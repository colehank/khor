# G1 first slice: validated terminal reply timing

Baseline `686096931` is a local candidate **after** PR #166's actual remote head
`7429496f3`. No dependency, selector, timeout, protocol math, probe, idle task or
business replay changes are included here.

## Actual producer and current consumer

`TerminalClient::exchange_observed` measures the original exchange start through
successful parsing and identity checks of its reply, after the existing transport
policy/current-authority checks. Lease metadata must also validate. It records
only positive replies of Read, WriteReady, Input or original-number Receipt.
The private sample retains exact scope/grant/epoch and connection identity; none
is serialized. Every new exchange invalidates the preceding sample first, so
cancelled/dropped, refused, malformed or unknown-failure operations cannot expose
old evidence as the current operation. Attach/Detach/KeepAlive are not samples.
Input's positive *unknown* reply remains an unknown write result; recording a
round trip does not certify delivery or permit Input replay.

`TerminalClient::diagnostics()` consumes this sample in the existing CLI
`--observe-network` before/after diagnostic path. Fallback diagnostics use the
currently selected native or Peer Relay inner client's diagnostics. One optional
`business_reply` object is appended locally; existing remote Reply schema and
ordinary absent-field serialization remain unchanged. This is no new remote
message, metadata grant or authority check. At most one sample plus its private
binding is retained per terminal client; there are no new tasks or queues.

The object has only:

- operation enum string (read/write_ready/input/receipt), connection_type mode,
  connection_generation local to the terminal client, completed_sample count;
- process-local monotonic request_started_us, completed_us, observed_at_us.

Elapsed business time is `completed_us - request_started_us`; age is
`observed_at_us - completed_us`. It includes local authorization/storage,
serialization, transport, remote processing, scheduling and reply validation.
It is **not pure network RTT**. It does not attribute bytes to whichever path is
selected after completion. Equal stats or repeated diagnostics do not increase
the sample counter. A changed scope/grant/epoch, replacement/closed connection,
or failed operation hides/clears the sample. No identifiers, cookie, address,
body, request number or key enters this optional local object.

The shared process clock permits a consumer to freeze an observation marker and
require a new sample's *request start*, not merely its completion, after that
marker. A request started before the decision and completed after it is not
post-decision round-trip evidence. This slice exposes the facts, not a dormant
always-false promotion field or a new selector framework.

## Noq 1.7 public API assessment

`noq-proto/src/shared.rs::ConnectionEvent` is an opaque wrapper with crate-private
variants: it is input from Endpoint to Connection, not an application ACK event
subscription. `noq/src/lib.rs::ConnectionEvent` is private driver plumbing.
The public proto Event/PathEvent and iroh PathEvents expose lifecycle, not the
old ACK sample counter and packet-sent/ACK-processed timestamp contract.
`PathStats::rtt`, frame ACK counts and UDP counters cannot distinguish a new
same-valued RTT sample from old/repeated/delayed observations. No private access
or copied Noq implementation is introduced. Fresh-ACK G1 remains unproven; absence
of its metadata never becomes permission to promote a path.

## Executable verification

On the authorized build machine:

```
cargo test --offline --locked -p khor-host --features p2p --lib business_reply_evidence_is_measured_scoped_and_never_an_ack_or_path_sample
```

Require exactly one test executed, not zero. It uses real paired identities,
TLS/QUIC and terminal Host authorization. As in the existing terminal race lab,
a typed private Node backend controls the final Read reply (two Read calls only),
including 120ms application delay. This is not a real PTY/NFS performance claim.
Checks include actual sample increments, unchanged counter on repeated stats,
application time retained, strict post-observation issue order, scope isolation,
refusal clearing, closed connection exclusion and an identity-free JSON object.
Existing terminal recovery and original-ID tests remain necessary for inputs.
Source-only preparation ran rustfmt/diff checks, not this Rust test or binaries.

## Next small consumer: explicit read-only carrier comparison

The feasible next step is in `FallbackTerminal::act_once`, for actual foreground
Read only, with its existing explicit SinglePeerFallback plan. Do not rank from
Input/Receipt/KeepAlive samples. Keep the current writer and original pending
Read alive. A candidate's existing authorized read-only preflight plus a bounded
same-scope Read may collect end-to-end carrier cost without acquiring write
control; no idle probing. Freeze a decision observation marker, require starts
of both actual read samples after it, same current scope/grant/view and connection
generations, a predeclared recent window and repeated material business-latency
benefit. Missing/incomparable samples keep the original carrier. Candidate
failure/revocation must not disturb it. Input routing changes require a separately
verified exact-binding handoff; unknown writes continue only original-ID Receipt.

This is **carrier-level application performance**, not per-path ACK quality.
Public iroh currently cannot attribute this exchange to each native IP/Relay
path, so replacing native PathSelector with these timings would be unjustified.
Before implementing comparison, freeze sample/request caps and gain/stability
criteria; test healthy native jitter/no promotion, genuinely faster Peer carrier,
slow application on both, old-request late reply, changed grant/connection,
no idle traffic, candidate cancellation and original unknown-input once-only.
A narrow native ACK metadata/recompute interface, if still required for full G1,
needs a separate proposal and does not follow from these business measurements.
