# Readonly publication and writer succession

Base: `443b3d3fc`, with the accepted original-view ABA regression/fix replayed
as `c5574518e` and `3658fc4b9`. This branch does not contain the separate
`40e498da3` metadata-count RED or its probes. New code is Unix test-only.

```sh
cargo test --locked --offline --features peer-relay,tasks -p khor-host --lib readonly_completion_ -- --test-threads=1
cargo test --locked --offline --features peer-relay,tasks -p khor-host --lib attached_read_regression -- --test-threads=1
cargo clippy --locked --offline --features peer-relay,tasks -p khor-host --lib --tests -- -D warnings
```

The fixture uses native authenticated QUIC, a committed write Attach, an
independent readonly Attach with the same grant/scope, and one actual Read. Its
one typed P1 executor is synthetic, not a PTY. A per-gateway cue runs only after
`complete_observed_read` has returned successfully, with its filesystem permit
and session lock released. At that cue the original Read is still outstanding.
A third native client explicitly resumes that same writer in the original
Read's remaining five-second budget. The fixture verifies a changed committed
writer and the untouched readonly view instance/deadline before releasing the
cue. No sleep establishes this ordering. The executor count remains exactly
one, the original bytes must arrive on the original live reader connection.
A second case revokes the real terminal grant at that same point and requires
refusal. Missing setup or mutation deadlines remain failures; cleanup waits do
not qualify as successful prerequisites. Client close, server connection
cleanup, backend join and Lab shutdown all run before final verdict assertions.

## Why the broad reduction is not equivalent

The completion proof deliberately compares its original writer against the
writer current at executor completion. The final readonly publication check
requires the current authorized view; it does not pin that earlier writer.
Moving the original completion proof to final publication would reject the
normal succession above. Conversely, simply deleting the earlier proof would
lose its earlier rejection boundary. Neither is an equivalent optimization.
The existing final fresh authorization check must remain. No product reduction
is included here, and the independent two-round RED is retained as evidence of
cost, not a requirement to delete a check.

## Successful uncontended ordinary Read: source-level IO inventory

For an already attached view, `progress=false`, no renewal/implicit restore,
no forwarding context, and no lock retry:

| Stage | PairRecord reads | identity loads | Session loads | general-IO admissions |
| --- | ---: | ---: | ---: | ---: |
| initial terminal_lock | 1 | 0 | 0 | 1 |
| terminal_dispatch_once | 1 | 1 | 1 | 1 |
| completion terminal_lock | 1 | 0 | 0 | 1 |
| complete_observed_read body | 1 | 1 | 1 | 1 |
| final terminal_response_allowed | 1 | 1 | 1 | 1 |
| total | 5 | 3 | 3 | 5 |

These are calls, not NFS RPCs or latency measurements. The dispatch also loads
the private Node endpoint and performs the actual P1 exchange; session-lock
acquisition and filesystem validation add metadata work. Lock contention repeats
terminal_lock reads. Framed progress, forwarding and renewal add other checks
and are outside this inventory. An ordinary Read does not publish attachment
metadata or perform the writer's highwater/pending/delivered fsync sequence.

The 40e native result establishes two final-check rounds, not which filesystem
call dominates. The latest no-competing-build 800-sample acceptance being green
also does not establish the cause of prior tails. NFS metadata latency, waiting
for one of four general-IO slots, blocking-pool admission, the real executor,
and UI-worker queueing must remain separate hypotheses. Previously captured
long identity/record checks make metadata a plausible cost; they do not show
file-task contention, especially when failures preceded file-task startup.

The narrow next measurement is the existing default-off bounded IO capture:
separate permit-admission-to-worker-start, record/identity/session work, real
session-lock contention and executor exchange, within each process's clock.
Do not add these samples across mixed process clocks or label a missing marker
as zero. No authorization cache, persistence rewrite suppression, new retry,
new deadline, capacity increase or background polling is justified by this
source inventory. Any upper-layer duplicate-read coalescing must first prove
identical binding/cursor/lifetime and cancellation semantics independently.
