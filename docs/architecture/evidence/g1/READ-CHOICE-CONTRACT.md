# Foreground read choice — proposed frozen contract, awaiting owner confirmation

Parent `7257017a1`; isolated branch `feat/rebuild-qa1-read-choice`. This commit
contains documentation and lightweight acceptance controls only. No product
selection is enabled. These candidate gates add to G1/G2 and existing deadlines;
they do not replace or weaken the historical p2/p3/p6/p7 or G1 ACK requirements.
Read-choice business latency remains end-to-end, never fresh ACK/network RTT.

## Proposed fixed caps and eligibility

- Explicit SinglePeerFallback, auto primary, one exact source/target/Session/
  generation/attachment/current terminal and forwarding-grant context. One
  candidate (the existing configured middle) only, no neighbor enumeration.
- Only actual foreground Read events drive it. Two successful primary Reads
  >=200ms in a 2s window permit one observation episode. Faster healthy primary
  causes **zero** extra reads, handshakes or candidates. Passive/background Read,
  KeepAlive, Input and Receipt do not qualify. No idle/probe timer.
- At most one preparation, capped at 750ms, no retry. Setup may issue at most one
  existing target sentinel Read; audit its exact real dispatch count before
  wiring the product. Three additional measured candidate Reads maximum. No
  added primary probes: comparison uses three later real user Reads issued after
  the frozen decision marker. Missing counts fail the episode, not increase caps.
- One candidate Read per later foreground Read, <=500ms and remaining original
  operation deadline. It cannot delay delivery of the original reply or acquire
  extra deadline. Candidate work starts only after that reply and consumes its
  remaining budget. If ownership/cancellation prevents this structure safely,
  stop and revise the proposal rather than spawn an unowned background loop.
- Absolute episode <=8s, at most three pairs, >=2s observation span; data older
  than 2s cannot be compared. Every pair must improve >=25% AND >=10ms, and
  candidate max/min <=1.5 across all three. One outlier, missing/refused reply or
  inconsistent context prevents selection. No switch during collection.
- At most one episode per 60s per view; no automatic idle rearm. On expiry,
  cancellation, revocation or context change, discard candidate and all samples.
  A cleanup-only expiry may release a held carrier but emits no business probe.
- Selection affects **future Read only**. Original writer/lease and every Input/
  Receipt remain on their existing semantics/path. No Input resend, unknown write
  replay, writer stealing or grant renewal beyond existing authority.

The 200ms eligibility threshold is deliberately conservative for this first
increment: it is not the inherited universal speed policy and does not claim
optimality for every 80ms vs 40ms route. It covers the material 300ms vs 80ms
carrier case while avoiding load on fast healthy direct connections. New numeric
gates must be approved before running; none is adjusted from measured outcomes.

## Reuse and boundary that must be proven first

`FallbackTerminal::act_once` currently owns full-view fault handoff. Its `active`
carrier is also used for Input, so it **must not** be repurposed for read-only
speed selection. A distinct bounded read candidate is required if implemented.
`terminal_via_with_options(prefetch_initial:false)` prepares the existing
explicitly authorized two-leg carrier. A read-only attachment must be proven to
leave the original writer/attachment/lease untouched before collecting anything.
If the existing Ready/sentinel path has more than one actual Read, or readonly
attachment cannot preserve exact authority, stop for owner review—do not silently
raise the four-extra-Read cap or weaken binding equality.

Connection-local business_reply facts from the parent provide issue/completion
ordering; use private exact context and connection identity, not JSON labels,
as authorization. Independently created candidate connections have generation
zero too, so the numeric generation field alone never proves equal identity.
A post-decision completion of a pre-decision request cannot satisfy a pair.
Native IP/Relay paths within one connection still lack attributable ACK samples;
this contract cannot replace their PathSelector or claim full G1 closure.

## Required before/after executable proofs

Use real paired TLS/QUIC to the same terminal Host with typed private Node/PTY
fixtures, plus actual authorized two-leg Peer Relay. Do not stub the whole
protocol. Freeze source/binary hashes, phase order and all attempt counts.

1. Fast healthy primary, long foreground Read series: zero extra candidate work,
   no switch; idle/background/control operations also zero.
2. 300ms native vs ~80ms complete Peer path: three accepted post-marker pairs,
   no premature selection, future Reads use the proven candidate. Reverse speed,
   jitter, slow backend on both and one lucky reply must not switch.
3. Original Read delivered under the original 5s gate regardless of candidate
   cold start/timeout; candidate preparation/cancellation cannot block it.
4. Same source/target/grant/view only: wrong actor/session/generation, revoked or
   replaced grant, same numeric generation on another connection, old request
   late return and cancellation invalidate all evidence and do not restore it.
5. Original writer identity/lease unchanged while candidate exists and after
   selection; one Input side effect and original-number Receipt semantics remain.
6. Persistent stall to restored availability remains covered by existing G2
   fallback: no candidate warmth may replace that cold recovery test. Shared
   sibling healthy connection remains unaffected, slots/threads reclaimed.

Current lightweight controls:
`python3 -B -m unittest discover -s tests/peer-relay -p read_choice_contract_test.py`.
They freeze the proposal only, not a substitute for production Rust or real
network tests. Implementation and real test commands follow only after approval.

## First prerequisite fixture (product choice still disabled)

```
python3 -B tests/peer-relay/read_candidate_admission.py \
  --peer /absolute/bin/khor-peer --node /absolute/bin/khor-node \
  --host /absolute/bin/khor-session-host --root /private/new-admission-root
```

Use matching `p2p,peer-relay` capable binaries from the parent candidate. This
runs real A/M/B paired TLS/QUIC, actual private Node and native PTY, and the
existing typed RuntimeGate only to observe actual Read/Input dispatches. The
primary is a healthy direct-private control here; auto Direct/Relay before/after
performance remains the following stage, not claimed by this prerequisite.

An original writable view is attached first. The two-leg candidate attaches
**read-only with the identical attachment scope**, performs exactly three real
cursor-zero Reads, and must leave original WriteReady/next request unchanged.
Setup's target sentinel Read is counted and must equal exactly one. Original
Input then produces one file side effect; a candidate Input must be refused
without reaching Node; original writer stays writable after candidate exits.
Same original Shell/Host/generation and all three forwarding slot pools are
checked. After End/teardown the side-effect file must still contain one X.
The JSON is bounded booleans/counts/categories only; private stderr remains in
that exclusive root. No selection is enabled by this commit. A fail or a setup
count >1 stops product implementation rather than relaxing the approved cap.

Source-only preparation parses this Python fixture but does not execute it.
The coordinator should run it before any read-choice product branch is enabled.

## Approved opt-in candidate and independent execution

The owner approved the frozen `c17b50cd0` contract. Prerequisite `6afa1ad2c`
was independently accepted on WSL2 (`adm20bws`): one setup sentinel, three
readonly business Reads, one original Input, original writer/PTY retained,
slots reclaimed and one side effect after End. **Both host and CLI binaries
must enable `peer-relay` (which includes `p2p`).** A p2p-only build rejects the
prerequisite at setup and cannot validate this experiment.

The candidate is **off by default**, including when `--peer-relay-fallback`
is supplied. Add `--foreground-read-choice` alongside that existing explicit
fallback plan to opt in. It has no neighbor discovery, idle Read or Input/Receipt
selection. Collection starts only after the primary reply has completed; the
controller owns one bounded actor and aborts it on cancellation/drop. A closed
primary connection aborts preparation/in-flight work. Context is rechecked
before and after a selected Read, including the primary route generation and
fresh/stale state, attachment, terminal grant, write epoch and writer rights.
Original grant/forwarding checks and IO/slot admission remain authoritative.
An unknown/missing context never promotes. A failed candidate Read uses only
the remaining original deadline for the unchanged primary/G2 operation.

Production unit entry (run on the authorized build machine):

```
cargo test -p khor-host --features peer-relay --lib read_choice::tests
```

The real Linux matrix reuses the private HTTP Relay, original UDP interposer,
RuntimeGate and native Node/PTY. The same binary is used before/after; no
protocol is stubbed. `baseline` is old cold-G2 opt-in only; `healthy` adds the new
flag to a fast direct primary; the other cases keep the primary on the real
Relay and add 75ms per intercepted data frame. Candidate TLS/QUIC stays direct
through the single explicitly authorized middle. These are **carrier business
completion costs**, not RTT, path ACK or a claim that G1 ACK freshness is solved.

```
python3 -B tests/peer-relay/read_choice.py \
  --peer "$BIN/khor-peer" --node "$BIN/khor-node" \
  --host "$BIN/khor-session-host" --relay "$BIN/private-relay" \
  --interposer "$BIN/peer-relay-udp.so" \
  --root "$PRIVATE_NEW_ROOT" --case choose
```

Use a different exclusive root per case: `baseline`, `healthy`, `choose`,
`revoke`, `cancel`, `generation`, `candidate-loss`. `baseline` and `healthy` require exactly six
user Reads and **zero** extra work. Material-choice cases require six user Reads,
exactly one sentinel and three measured extras (10 target Reads total), genuine
production selection and no idle Read. User cadence is fixed at 0/0.7/1.4s,
then selection is attempted at 2.05s; no fixture request is added to rescue
collection. Cold prepare >750ms, candidate Read >500ms, unstable candidate
latency or insufficient gain stays red. No threshold is learned/relaxed.
`revoke` rejects a subsequent Read, `generation` Ends the original session, establishes a real new Session, and
rejects an Attach carrying its old generation against that new binding; `cancel` holds an actual selected Read after its real Node reply, interrupts
the owned controller, releases the late reply and requires no stdout result and
slot reclamation. `candidate-loss` stops the owned middle and verifies a future
Read succeeds over the unchanged primary.
Other cases check original WriteReady/sequence and one actual Input side effect.
Logs drain into bounded memory pipes, then persist after shutdown. Counts are
rechecked after shutdown; trace overflow, incomplete stderr, fixture errors and
cleanup failures fail the run. These cases do not yet prove every in-flight
revocation/replacement race; that boundary remains required before broad enable.
The original `fallback.py` cold recovery matrix must also run **without** the
new flag. No warm read candidate may substitute for its persistent-stall proof.


The production-state unit suite additionally mutates each exact context field
(source, target, Session, generation, attachment, terminal/forwarding grants,
write epoch, writer rights, connection identity, same-connection route generation,
middle and hint). Each change calls the production invalidation function, aborts
its owned pending task, rejects an old completion sender and preserves cooldown.
This is an ownership negative control, not a replacement for real in-flight
terminal revocation/Host replacement and continued-stall G2 integration evidence.
Local checks for the fixture's missing/over-cap count failure paths:

```
python3 -B -m unittest discover -s tests/peer-relay -p 'read_choice*_test.py'
```

Source-only review ran rustfmt parsing/check, these five Python controls and
`git diff --check`; it did not compile or execute the Rust or native matrix.
The graph snapshot did not cover the new module before commit, so graph risk
scores are not type, concurrency or acceptance evidence. All integration results
remain pending independent execution, including noise/jitter falsification.

## Independent cancellation/retirement observation

Turing's original selected-Read cancel sample exceeded the strict 1s process
exit gate after `invalidated`; WSL2 passed. Keep that red sample. Invalidation
alone does not prove worker or endpoint retirement. With the existing
`KHOR_DIAG_TRACE=1`, the opt-in CLI now records fixed `read_choice_shutdown`
stages (signal, losing foreground dropped/endpoint close started, endpoint
close finished) with process-monotonic elapsed microseconds. The worker records
abort-requested and worker-dropped separately. Worker-dropped is **not** a slot
or adapter completion certificate. No new probes, authority reads, timers or
close-policy changes are introduced.

The fixture retains the unchanged 1s exit assertion; on timeout it still records
elapsed time/exited/exit code and exports all three possible shutdown facts
without treating missing completion as zero. Slot wait retains its 8s budget and
records changes in the three owned pools as `[source,middle,target]`; observation
overflow is incomplete. `candidate-loss` returning over primary does not certify
slot reclamation. Native endpoint close still uses existing QUIC shutdown/drain
and its existing bound; no custom-carrier shortcut is applied to that shared
business endpoint. Final stderr and side-effect verification remain required.


## Correction to the original generation scenario

The original Turing and WSL2 `ended_generation_accepted` samples remain red
records of a **false fixture premise**, not evidence of an authorization bypass.
`End` kills the Shell without replacing Session/generation. Session Host Read
returns retained output/EOF; Node also serves `final.json` after End. That
existing behavior is retained (Node generation check precedes final Read).

The corrected `generation` scenario creates a real second Node Session after
ending the old one and requires distinct actual IDs/generations. Using unchanged
real TLS/QUIC/Host checks, Attach to the new Session with the old generation must
be denied **before any Node dispatch**. The positive control attaches to that
same new Session with its own generation and completes a real Read. No metadata
is edited and no protocol scope is rewritten by a stub. This proves stale
cross-binding generation rejection; it does **not** claim a same-Session in-place
rollover, for which the current protocol exposes no operation. Same-connection
route-generation/context replacement is separately tested in production Rust
state controls. Frozen six-Read comparison/sentinel/extra caps are checked before
this post-selection boundary experiment and are unchanged.

## Preparation cannot outlive the frozen primary authority

Independent review found that the original preparation intersected the original
operation deadline and 750ms cap, but applied the frozen authority deadline only
after Ready. The red control commit extracts the actual production deadline
function without correcting it, then exercises expired authority, a pending
prepare at 10ms expiry and a result completing at that exact instant through the
same production `candidate_within_deadline` gate. The old behavior must fail.

The correction takes the earliest of all three existing bounds before polling
preparation. Expired authority never polls the factory. Each stage boundary is
strict (`now < deadline`): a late carrier result cannot start Attach, late
Attach cannot be accepted, and expiry before publishing Prepared is failure.
The existing gate rejects same-instant/past-deadline completion. Cancellation
still drops the flow and owned worker; no second candidate, new timer budget,
authority renewal, Input replay or extra measured Read is introduced.

```
cargo test -p khor-host --features peer-relay --lib read_choice::tests::preparation_
```

These Rust tests remain for independent execution on the authorized host;
MacLab only parsed/formatted the source.


## Distinct cooperative and unannounced middle interruption controls

Keep the existing `candidate-loss` SIGTERM injection. `candidate-loss-kill`
uses SIGKILL with the same binary, scope, grant, primary Relay impairment and
measurement cadence. Neither changes the configured 60s forwarding grant.
Both require the seventh Read to return over the primary and one original Input
side effect; all three owned resource pools must be zero **before 8s**, including
latency spent checking the final counts. The original failure is retained.
After an 8s failure, up to 35s of observation may record the actual release time
and changing counts; late zero never changes the verdict or exit status.

SIGTERM's prior default behavior killed the middle without QUIC CLOSE: the CLI
only listened for SIGINT. The target then had no immediate closure evidence;
current transport defaults permit 30s idle and ordinary terminal idle is 30s.
Adding cooperative SIGTERM service shutdown must therefore not be presented as
proof that unannounced SIGKILL loss is reclaimed within 8s. Report both outcomes.
No new polling packets, shorter experiment grant or global timeout is allowed.


The cooperative fix registers the public Tokio Unix SIGTERM stream before
printing service Ready, for forwarding CLI services only. SIGINT and SIGTERM
both enter unchanged `PeerHost::serve` endpoint/task shutdown; no transport drain,
lease, scope, forwarding budget or business operation is modified. SIGKILL has
no handler and remains the independent unannounced-loss sample. Re-run both
cases against matching binaries; the original target slot failure is retained.

```
cargo test -p khor-cli --features peer-relay --bin khor-peer peer_forward::tests::service_shutdown
```


## Optional observation of an unqualified candidate (strict verdict unchanged)

`ch23tu/revoke` completed its second primary Read in 2296.65ms: the first
completion had already left the fixed 2s trigger window. Zero episode/extra
work is correct there; it does not exercise the intended post-selection revoke
premise. `ch23tu/cancel` completed three comparison Reads but did not select.
The collected summary lacked their candidate costs/actual gate result, so it
cannot distinguish unstable/insufficient/stale data from a selection defect.
Both original strict reds remain; slow candidates must not be forced to win.

Run a new exclusive sample with the existing command plus `--observe-choice`.
It adds no request, delay, warmup or threshold adjustment. The actual production
predicate now returns a fixed rejection/eligible enum; its boolean thresholds
and existing production unit controls are unchanged. Optional records include
its exact pair count/decision marker/observation time/span, trigger-window facts,
context/episode/worker retirement, and the already-existing paired primary and
candidate request costs. No independent Python model decides eligibility.
The new parser validates only schema and elapsed arithmetic, not selection.

Observation is gated by `KHOR_QA_READ_CHOICE_OBSERVE=1` (the option sets it),
records at most 32 fixed observations/process plus one incomplete marker, and
exports only numeric fields and enum values in `choice_observation`. Missing,
malformed or saturated records stay incomplete. The default path constructs no
observation JSON and adds no stderr IO. All original assertions/verdicts remain:
not reaching the positive case's eligibility premise stays red and requires a
separate explanation; it is not evidence that product must select a slower or
unstable candidate. Eligibility at one poll also does not certify that its
carrier remained available until a later Read. Selected-path, permission,
original deadline, cancellation and resource evidence remain independently required.

For `baseline`, selection is deliberately disabled, so optional choice
observations are explicitly not applicable/null; no missing event is treated as
an observed zero. All enabled-choice cases still require complete observations
when the option is requested. This does not change baseline business assertions.
