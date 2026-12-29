# Original terminal read/control proof diagnostics

This increment changes no authorization, retry, input, renewal, display lifetime,
refresh frequency or deadline. It adds fixed-stage timing evidence to the
existing real-process ignored test and the same development QA Viewer path.
The source-only Mac did not build or run this test.

On the authorized acceptance host, keep one frozen source/binary set and the
same filesystem location that reproduced the failure:

```sh
KHOR_DIAG_TRACE=1 KHOR_TASK_TEST_BINS="$QA_BINS" \
  cargo test --locked -p khor-desktop --features task-results --lib \
  receipt_client::shell::live::independent_reader_explicitly_takes_over_once_and_loses_only_the_terminal \
  -- --ignored --exact --nocapture
```

Use the existing test; no new synthetic transport, substituted process, extra
session or replacement terminal is created. `cargo test` compiles the observer
under `cfg(test)`; a development real window may use the existing `qa` feature.
Normal non-QA builds neither read this environment flag nor emit these lines.
Without the exact opt-in value `1`, observation is inactive. The original 5s
request/display, 20s live-test observation, 600ms terminal reads, 2.5s Task
refresh and explicit attach/control rules remain unchanged.

Only `KHOR_TASK_VIEWER stage=<fixed> outcome=<fixed> elapsed_ms=<bounded>` is
exported. Durations cap at 60000 (that value means at least 60s). There are no
Task/Run/session/device identifiers, addresses, grants, input/output/body,
paths or raw errors. Unknown stage/outcome strings collapse to `unknown`.
The two new Rust controls verify that filtering and preserve the distinction
between explicit denial and expired evidence. Original shell tests remain
responsible for revoked/expired bindings and late frames not restoring input.

Interpret stages without assigning a cause before the evidence is present:

- `test-transfer` measures the fixture's blocking revoke/revoke/grant commands;
  its UI does not tick while waiting for that administrative reply. Subsequent
  test stages distinguish read-first from take-control and keep their 20s bounds.
- `local-state` measures the existing identity, admission and network policy
  file checks. These are synchronous in the existing current-thread reader;
  long filesystem stalls can delay timer polling. No checks were cached/skipped.
- `progress-queued`, `progress-worker`, `progress-context`, `progress-result`
  distinguish enqueued work, worker processing, actual Context RPC and the UI's
  total wait. TaskReply `denied` is a real explicit server response; `unknown`
  or a timeout is not denial. Terminal queue latency is measured from its
  existing original command deadline, without allocating a new budget.
- `authorize-before` / `authorize-after` report the actual Context reply state
  and the unchanged binding check result. A confirmed Context with no visible
  session or write right is `session-not-visible` / `write-not-visible`; it is
  not relabeled as a whole-Task denial or a local proof expiry.
- `terminal-attach`, `terminal-renew`, `terminal-read/input/receipt` isolate the
  existing operations. `not-confirmed` is the existing boolean reply, not an
  invented grant-denial diagnosis. `terminal-authority=authority-lost` is the
  existing typed authority check. No operation or input is sent again.
- `progress-visible-expired` followed by `terminal-port=no-current-context`
  identifies local expiry of the last displayed Context. `binding-mismatch`
  instead means a current Context no longer matched. `terminal-visible-expired`
  identifies the terminal's own proof expiry. Cancellation/closure remain
  separate from explicit denial. Expired proof is still hidden immediately.

The old fixture's `task terminal renewal denied` line is from its **original
creator CLI**, which remains alive after `transfer` explicitly withdraws that
writer. The CLI disables further heartbeat after that refusal. That inherited
stderr line alone does not identify a desktop renewal failure. The Viewer has
its own fixed `terminal-renew` evidence now. The original Shell stays the same.

The prior failure's progress-expired notice establishes that a proof missed its
display deadline; it does not establish which RPC or local file check stalled,
or whether a fresh grant was explicitly denied. Shared worker ordering and
two Context RPCs around each terminal read can accumulate latency; independent
NFS create/fsync statistics cannot prove that path was the cause. Enabled
observer output also has measurement cost, so keep the untraced reproduction
as a control. No functional fix should be selected from timing averages alone.

After local expiry the existing code stops the terminal and requires explicit
reattachment; a late progress reply cannot automatically restore an old input
controller. Pending input remains eligible only for its original receipt. The
separate 90s observation-follow window is unchanged and cannot explain a failure
before that time. Do not extend any of these bounds to make this smoke pass.

## Deterministic client-only blockage red and safety controls

The new ignored regression deliberately retains the original production single
worker. All seams are `cfg(test)`, private to one cloned Settings scope; there is
no global delay, environment gate, production API, dependency or CI change.

```sh
KHOR_DIAG_TRACE=1 KHOR_TASK_TEST_BINS="$QA_BINS" \
  cargo test --locked -p khor-desktop --features task-results --lib \
  receipt_client::shell::live::fresh_context_completes_while_a_client_only_read_is_gated \
  -- --ignored --exact --nocapture
```

It reuses task_control.py's one original real PTY, actor/grants and process
cleanup. After two real Read frames, the third pure Read is gated **on the
client**, after existing authorization/attach and before terminal.act, by
scoped entered/probe/release cues. No server Read or management lock is held.
The original Context must expire before the last frame and the gated Read's
own deadline; all must still be current at setup. A fresh Context is explicitly
queued only after confirming there is no unrelated query in flight.

The probe then fetches a real same-Task Context using the **same already chosen
RoutingClient/endpoint/principal**, with original admission checks. If that read
cannot confirm the same binding before the existing Context deadline, setup
fails rather than attributing the problem to the local queue. After that
positive control, the normal queue must start and complete its own Context while
the Read gate and original proof remain valid. Cue waits consume only the
remaining original proof lifetime; they allocate no new request/display budget.
The original single worker is expected to fail with the fixed message
`fresh Context starved behind the client-only blocked Read`, because it is
awaiting Connection::next and cannot poll the queue. A timeout/denied direct
control, unstaggered deadlines or an expired gate has a distinct setup failure.
The gate is always released and the fixture reaped through its existing EOF
cleanup **before** the expected red assertion. No desktop Input, new session,
extra identity, endpoint or grant is issued.

The corresponding state-only controls use the existing Viewer::with_queue,
actual Port/Screen and oneshot responses with manual Instants, not a sleep:

```sh
cargo test --locked -p khor-desktop --features task-results --lib \
  receipt_client::viewer::tests::context::context_refresh_cannot_extend_a_frame_or_revive_an_expired_controller
cargo test --locked -p khor-desktop --features task-results --lib \
  receipt_client::viewer::tests::context::explicit_identity_or_grant_loss_clears_even_unexpired_context_and_frame
```

Context expires at 5.0s, the second frame at its original 5.6s, and a refresh
issued at 2.5s has its original 7.5s deadline. Arrival at 4.9s may retain the
controller only until the frame's own 5.6s; arrival at 5.1s may restore fresh
Task progress but must not revive the already-retired old controller. A late
frame cannot restore it. Explicit identity/grant loss clears both immediately
at 2.6s, even though both prior proofs remain unexpired. These safety controls
are expected green on the unchanged original behavior.

This isolates asynchronous local queue obstruction. It is not proof that NFS
caused the historical failure, nor that interleaving futures can solve a
synchronous filesystem call blocking the whole current-thread runtime. The
QA.1 server management-lock case is a separate layer: the direct same-endpoint
Context control here must succeed before local scheduling can be blamed. No
product concurrency change is included in this red-test commit.

## Bounded Context interleaving after the independent red

The independent `80fa76b8e` source retains the serial worker and was observed
red on Turing (`fresh Context starved behind the client-only blocked Read`),
with the direct same-client Context control authorized while the client gate
was held. Its four Context state controls passed. This supports a local async
scheduling fix, not a claim that all NFS stalls are resolved.

The worker still owns one current-thread runtime, one selected Channel/endpoint,
and one terminal connection. It records only the binding/write permission and
original deadline of the last successfully delivered supported Context. During
one terminal operation it may interleave **one** same-TaskRef Context, only while
that exact binding proof is still valid, the negotiated generation supports
Context and the existing task connection is open. A Run, activity, body,
other-task/store/node, changed binding/generation, missing write permission,
legacy negotiation, expired proof or expired request remains serial. There is
no separate thread, endpoint, reconnect, new grant, retry or fallback operation.
The original bounded UI queue remains capacity one; a dequeued incompatible
request may occupy one additional local deferred slot until the current
terminal operation completes. Every request now carries its existing UI
issue-time plus five-second absolute deadline, so this slot grants no new time.

Both futures are polled: a successful refresh cannot cancel or restart Input.
The same local identity/pair/network checks run before and after its Context RPC.
A real refusal/change or cancelled/expired query retires the route as before;
a confirmed Context that removes the old session/write permission retires that
terminal without removing valid Task progress. Any already reserved Input stays
unknown in the original ledger and is eligible only for its original Receipt.
Terminal operations keep their original pre/post authorization, selected writer,
generation checks and absolute command deadline. A Context is never an input
receipt, display extension or permission to revive an expired controller.

The deterministic gated regression above now also drops the Viewer while the
Read is still gated, waits for the actual worker-close cue within that Read's
remaining original budget, and requires the gate to have been dropped before
owned fixture cleanup. No release cue is used to make worker shutdown pass.
The safety controls also cover an expired/cancelled request not being polled,
queued proof expiry and changed scope/permission, rejection of body/activity
interleaving, authoritative post-check errors removing the cached lease, and
an in-flight unknown Input remaining unreplayable after Context refresh and
revocation, including a rejected late Delivered frame.

Run the same real-process gated regression and original explicit-transfer smoke,
with and without `KHOR_DIAG_TRACE=1`, then the targeted ordinary controls:

```sh
cargo test --locked -p khor-desktop --features task-results --lib \
  receipt_client::channel::turn::tests::
cargo test --locked -p khor-desktop --features task-results --lib \
  receipt_client::shell::tests::context_refresh_and_revocation_do_not_replay_or_acknowledge_unknown_input
cargo test --locked -p khor-desktop --features task-results --lib \
  receipt_client::viewer::tests::context::
```

These state tests do not replace real host revocation or the original input
side-effect-once fixture. Synchronous filesystem work in `Settings::check`
can still block the sole runtime; no local-state cache, check removal, lease or
request extension is introduced. An independently slow/denied remote Context
still fails within its original budget and must never be reported as queue
starvation without the positive same-endpoint control.

## Separate synchronous-local-state red controls (01c677c30 baseline)

The vr29 trace does not attribute the whole 3427ms authorize-before span to NFS.
Its two `local-state` checks took 486ms and 481ms (967ms total); the intervening
Context RPC/other work consumed the remaining roughly 2460ms. The new async
Context lane can resolve that queue ordering but cannot preempt a synchronous
`Settings::check` on the sole current-thread runtime. That check still opens
and validates the real local identity, admission and network files. It is
read-only and takes no terminal writer lock; this is distinct from the earlier
server Read management-lock problem.

The following independent regressions retain synchronous production behavior.
The only local-state seam is `cfg(test)`, scoped to this Settings clone: a
condition variable holds the first synchronous check immediately before its
real filesystem accesses. It alters no identity, admission, network response,
clock, filesystem mount, global pool or system setting. Each test owns, releases
and joins its own caller/runtime thread even on failure. The existing five-second
UI budget bounds both setup and observation; cleanup happens before the expected
red assertion. They require no external binaries, PTY, NFS mount or network peer:

```sh
cargo test --locked -p khor-desktop --features task-results --lib \
  receipt_client::test_local_state::closing_the_ui_cancels_the_reader_while_a_local_state_read_is_still_blocked \
  -- --ignored --exact --nocapture
cargo test --locked -p khor-desktop --features task-results --lib \
  receipt_client::shell::fence::tests::a_local_state_read_crossing_the_ui_deadline_cannot_release_input \
  -- --ignored --exact --nocapture
```

1. The actual Settings::serve worker begins an ordinary Context request and
   enters the synchronous check. Only then does the test drop the UI response
   receiver and both queue senders. The worker must finish its event loop before
   the original request deadline while the synchronous read remains held.
   Original behavior is expected red:
   `synchronous local-state read blocked UI cancellation until its release`.
   The completion cue describes the reader event loop, not cancellation of an
   operating-system NFS call. Already-running filesystem calls cannot generally
   be killed safely; the test releases and joins that owned work separately.
2. The original input fence is factored verbatim into a private helper used by
   the real SelectedTerminal::input_next callback. A real paired Settings check
   starts before its original UI deadline and is held until that same deadline.
   The command queue intentionally stays open, so cancellation does not conceal
   a missing deadline check. The original helper can return success and reserve
   request 17 after that deadline; input_next would then proceed to its dispatch
   step, whose separate host-client deadline can be later than the UI deadline.
   Expected red is `input fence permitted dispatch after the original UI deadline`.
   This proves a **caller fence** violation, not a claimed wire write or side
   effect: the test never invokes a real terminal or sends Input. No Input is
   retried and no ledger state is erased or treated as Delivered.

Run the ordinary safety controls separately:

```sh
cargo test --locked -p khor-desktop --features task-results --lib \
  receipt_client::test_local_state::a_closed_ui_before_polling_does_not_start_local_state_io
cargo test --locked -p khor-desktop --features task-results --lib \
  receipt_client::shell::fence::tests::actual_pairing_revocation_during_the_read_still_rejects_input
cargo test --locked -p khor-desktop --features task-results --lib \
  receipt_client::shell::fence::tests::closing_the_original_input_queue_during_the_read_still_rejects_input
```

The revocation control really removes the paired target from the private test
identity; it is not a manufactured error or expired grant. It and the queue-close
control must finish their mutation before the original deadline and must reject
without reserving any request. A closed UI before first poll must never enter
the local-state seam. These should remain green on the original behavior; the
intentional reds are ignored by default rather than introducing a new CI failure.

No production offload/cache/retry or deadline fix is included. A candidate fix
must keep filesystem work bounded and owned after cancellation, prevent a late
result from authorizing dispatch, and keep the sole original deadline across
pre-authorization, offer, local fence, Input and post-authorization. Moving only
the reads off the reactor can improve cancellation/network responsiveness but
cannot keep a page visible beyond its existing proof when fresh local identity
or admission cannot be verified. No cached grant or extended display is a valid
substitute. The synchronous input callback requires particular care: moving only
the earlier authorization check does not remove its final blocking local fence.

## Fresh local reads isolated from the reactor

The independent `688a05c68` red was confirmed for both the blocked-reader
cancellation and the late input-fence reservation; real revocation/queue-close
controls passed. The green keeps those regressions and their original five-second
budget. It does not change display, grant, request or handoff durations.

All receipt Viewer local identity/admission/network checks now await fresh disk
work on Tokio's existing blocking facility. There is no new thread pool and no
authorization cache. The additional checker work has **one process-wide shared
slot across every Viewer**, acquired before spawning a blocking job. It is not
reallocated when a window/runtime is recreated. Async waiters occupy only the
existing bounded UI/terminal request positions; cancelled waiters spawn no job.

A queued job is aborted when its caller is dropped. A job already inside OS IO
cannot be killed safely: its closure owns that one slot until it really returns,
including after Viewer/runtime destruction. Cancellation and the original
absolute deadline are checked between identity, admission and network phases,
and every late result is discarded. The existing reader shutdown_timeout(1s)
remains; it does not synchronously wait forever for kernel IO. Therefore the new
checker can leave **at most one unfinished checker job/associated blocked IO
thread in the process**, not one per destroyed Viewer. Later Viewers wait within
their own original deadline or fail closed. Already-completed worker cleanup and
other existing Host IO admission are separate; this is not a new global limit
or policy change for every filesystem operation in the application.

The runtime/slot control actually cancels the first caller and waits for its
runtime shutdown while the test read remains held, then polls a successor on a
new runtime. That successor cannot enter another check. Only after the original
job returns does its slot become reusable. Separate Settings instances also
verify that the production slot is shared; test-only private slot injection
prevents unrelated parallel unit tests from blocking each other. A normal fresh
read followed by real pairing removal confirms that old authority is not cached.

Every asynchronous check uses the original issue-time deadline, including time
waiting for a slot. Explicit remote Context/Run refusal is parsed before waiting
for the local post-check; successful replies still require that fresh post-check.
Cancelling the UI drops the observer/read future immediately, even while the
bounded OS job is held. Terminal results crossing their command deadline cannot
be published as successful. The existing typed denial, generation, capability,
selection and server authorization rules remain in force.

The selected terminal keeps its old synchronous `input_next` API. A separate
`input_next_within` accepts an asynchronous observer and an absolute deadline
which can only shorten the host-client five-second limit. The same deadline
covers WriteReady, the one observer, and the one original-number Input; existing
PrepareInput/InputAfterReady protocol paths are reused. The observer is awaited
exactly once, is dropped on timeout/cancellation, and the deadline is checked
again after it completes. The desktop observer checks current local state,
deadline and queue cancellation before reserving the original receipt number.
Only an actual matching receipt after post-authorization can mark delivery.
A reserved input cancelled before/after handoff remains unknown and cannot be
resent; neither a fresh check nor an observer's success is a delivery receipt.
No C ABI layout, mobile call site, connection policy or normal feature changes.
MSRV 1.95 supports the standard AsyncFnOnce API used here.

Re-run both explicit red commands above (now expected green), the ordinary
revocation/queue controls, and the added normal/delayed/cancellation controls:

```sh
cargo test --locked -p khor-desktop --features task-results --lib \
  receipt_client::local_state::tests::
cargo test --locked -p khor-desktop --features task-results --lib \
  receipt_client::shell::fence::tests::
cargo test --locked -p khor-host --features peer-relay,tasks --lib \
  peer::terminal::input_observer_tests::
cargo test --locked -p khor-mobile-transport --lib
```

Host observer tests use the existing paused-clock test support: a completed
observer at the deadline is rejected, a past deadline never polls it, a pending
observer is dropped, a timely observer is awaited once, and its original refusal
is preserved. Desktop controls retain a delayed-but-current normal reservation,
unknown input/no second reservation, and cancellation while IO is held without
registering any input. Then run the original real PTY gated Context and explicit
reader-takeover/one-effect/revocation smoke, with and without the opt-in trace,
and strict clippy/format checks. `local-state-wait` now separates queue/end-to-end
check delay from the actual `local-state` IO span; neither logs identifiers,
paths, data, grants or raw errors.

This fix cannot keep a page visible when fresh identity/admission evidence is
unavailable past the existing proof deadline. That page must still retire; no
cached grant, longer display or automatic restoration of an old writer is added.

## Gated fixture setup and ordinary automatic follow

The high-NFS run which stopped at `setup already had an unrelated Context in
flight` failed a fixture prerequisite before the independent-refresh assertion.
The old setup loop called full Viewer::tick while waiting for two real frames
and the third Read gate. That also schedules ordinary 2.5s automatic Context
follow; its elapsed time includes work before terminal setup, not only the
reported client-gate span. A normal automatic refresh could therefore enter the
queue first. Its presence is not evidence that the explicit interleaving failed.

The scoped fixture now drives only the existing Port::tick during frame setup,
using the same actual Task Context and its original expiry. It does not mutate
follow/lease/deadline fields, cancel an unrelated pending request, retry setup,
drain a queue, fabricate frames or extend any observation budget. Expired Context
still supplies no active task and retires the terminal. The no-pending and
staggered-original-deadline assertions stay intact; only then does the explicit
lookup enqueue the request under test. All other live-smoke waits retain full
production tick and automatic follow, including ordinary reader takeover.

The deterministic state control exercises both drivers at the same manual
Instants. Setup must issue no automatic Context and leave its next-follow timer
unchanged; normal tick at 2.5s must enqueue the exact automatic Context with its
original five-second request deadline. Both retain the original Context/frame
expiry, and neither can revive a late frame at that expiry:

```sh
cargo test --locked -p khor-desktop --features task-results --lib \
  receipt_client::viewer::tests::context::terminal_fixture_setup_does_not_dispatch_follow_or_extend_any_proof
```

Re-run the same ignored real-PTY gate without retries, then the ordinary real
reader-takeover smoke. A setup which truly exhausts the original proof window
must still fail. This test correction does not change production recovery,
refresh cadence, authorization or IO scheduling.
