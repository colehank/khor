# Native slow-input RED controls

The initial RED commit changes tests only. It retains the existing authenticated QUIC/PTY,
revoke, suspend, rebind, unknown-receipt, queue-capacity and ordering checks in
`RemoteTests.swift`. The new controls run afterwards in the same Simulator app.
They use production TerminalSession, TerminalInput, TerminalController and
RemoteTransport, with a controlled synchronous RemoteOperations actor. They are
not a physical keyboard, a real slow network, or a real slow filesystem result.

Executor command (Mac build/Simulator host only):

```sh
bash apps/mobile/ios/build.sh remote-test
```

Use a fresh disposable Simulator as the existing script does. The script builds
the test-only app and unchanged transport/host targets; no signed iPhone package
is updated. `remote-device-qa-test` includes the same controls with existing QA
observability. Neither ordinary device mode nor normal Simulator mode includes
them. The existing remote-smoke 50-second deadline is unchanged.

The two expected RED rows in
`${CARGO_TARGET_DIR:-$PWD/target}/khor-ios/evidence/slow-input-controls.json` are:

* `blocked_confirmation_noop_boundaries`: while the first real actor call is
  blocked, enqueue committed Chinese text, CR, ASCII, DEL, Ctrl-U and direction
  keys, interleaved with actual core feeds producing empty responses and local
  resizes. Require exact byte order, coalescing of adjacent text only, and a
  Read before the next write batch after the blocked completion. The backend
  returns one unknown and resolves only its original receipt; no input resend.
* `full_queue_preserves_accepted_prefix`: fill the unchanged 32-event queue
  with a 1024-byte paste-sized edit, a Chinese committed edit and 30 keys, then
  submit one additional edit through TerminalInput's UIKit delegate. Require
  the accepted prefix to reach the backend unchanged, the original binding to
  remain usable, and explicit current-edit-not-sent feedback. Existing code
  revalidates and discards that prefix, so this must fail before the fix.

Chinese bytes here represent committed IME text; this is not a system IME
candidate test. The paste-sized edit does not read the system clipboard. The
80 ms hold runs on the controlled backend, not the production path. A two-second
completion watchdog prevents deadlock; existing test bounds are not enlarged.

A failed native assertion still exports the bounded, fixed-field JSON before
Simulator termination. Existing evidence is never overwritten. Booleans record
individual properties even when the aggregate row fails; `native_error` means
an operation failed instead of completing the assertion. No payloads, terminal
text, paths, device identities or credentials are exported in this JSON.

Source-only controls:

```sh
python3 -BS apps/mobile/ios/Tests/slow_input_summary_test.py
bash -n apps/mobile/ios/build.sh
git diff --check
```

## Path and intended next slice

UIKit commit -> TerminalSession.send -> RemoteTransport's bounded queue ->
RemoteClient actor -> the existing FFI Client/Runtime/MobilePeer Ready link ->
TerminalClient. The Rust endpoint and QUIC connection are already reused.
Task-bound Input, Receipt and Read each perform fresh Task verification; Input
also obtains the writer's original sequence via WriteReady. Unknown confirmation
queries that original sequence. These guarantees remain unchanged.

Current no-op response/resize events reset unsent text merge boundaries. The
pump may perform eight slow confirmed writes before reading remote output.
Queue overflow currently throws disconnected and revalidates the whole local
session. The proposed next slice preserves byte/event bounds and original
numbers: discard no-op boundaries, use a monotonic 40 ms read-age plus the
existing eight-write fairness ceiling, and reject only the overflowing edit
with typed recoverable feedback. No local echo, hidden retry, or transport/auth
cache is proposed. This is still a proposal, not implementation in this RED.

Independent actual ABI + QUIC + PTY slow-storage/relay timing remains required
on the executor hosts. Fast-backend throughput, revoke/rebind, direction keys,
DEL/clear, newline, maximum edits and read/write fairness must continue passing.
A second simultaneous read lane or merging an unknown receipt at the gateway
requires separate protocol/deadline analysis; these controls do not claim that
slow confirmation and output reads already execute concurrently.

## A1 implementation

The following slice stops ignored response/resize events from breaking an
unsent text run. Actual CR, DEL, Ctrl-U and escape bytes remain independent.
Only dequeue coalesces, preserving the 32-event admission bound and 1024-byte
transaction bound. A monotonic scheduling age yields to the original Read
once a write has completed and 40 ms has elapsed since the previous Read;
fast backends retain the original eight-write ceiling. Read still performs its
original permission checks, and no input or unknown receipt is replayed.
The native slow control also checks the production scheduling predicate at
0/1/7/8 writes and the 39/40 ms boundary. It does not claim simultaneous Read
while a synchronous backend call remains blocked.

## A2 implementation

Queue capacity now returns a typed local inputQueueFull error. TerminalSession
clears only the rejected edit's CPU input staging; accepted edits are already
owned by the bounded transport queue. If that authority-scoped clear fails,
the original revalidation behavior still applies. No transport queue is cleared
on ordinary capacity pressure. Other errors retain their original behavior.
The existing status label explicitly says this edit was not sent. A subsequent
ready notification preserves that notice; a new successfully admitted user edit
clears it. A replacement binding drops it. No terminal viewport is covered or
cleared, and no automatic retry is offered.

The capacity control now also preserves a synthetic rendered viewport, sends a
different new user edit after the accepted prefix drains, and proves the rejected
edit is not replayed or left in CPU staging. Existing revocation/rebinding gates
run unchanged before these controls.

## Independent overload-following-Return RED

Review found that the first successful new edit after capacity returns cleared
the warning, allowing an ordinary Return to execute an incomplete command. The
new native row overload_blocks_following_return fills the same 32-event queue,
rejects B through UIKit, waits for the accepted prefix to drain, then submits
one ordinary Return through UIKit. It waits for two further pump Read turns
and requires no extra bytes, the same binding, and the notice still present.
It does not resend B or alter any accepted bytes. On the current repair it must
fail following_return_blocked and notice_until_acknowledged, with original
prefix and binding preserved. The original two rows and all real protocol gates
are retained. The summary schema now has exactly these three fixed rows.
This remains a controlled backend + real native session/pump control, not a
physical keyboard or an actual execution of a truncated Shell command.

## Explicit overload latch repair

A local rejected edit now latches TerminalSession, so subsequent Return, paste,
IME commit and toolbar bytes cannot enter its CPU/transport queue just because
capacity returned. The already accepted prefix still drains unchanged. The
existing status/retry area offers “我来检查修正” only while this same binding is
ready with control. The message explicitly says no automatic completion or
resend occurs. Acknowledgement emits no bytes and changes no remote authority;
the user must inspect and decide how to repair the command. The test's later
new C edit is admitted only after this explicit action, never as an implicit
acknowledgement. No command is patched or silently truncated by this fix.

The correction token includes a distinct overload epoch and current binding.
It survives suspension/reconnection of the same authority, updating its binding
so old callbacks cannot unlock it. Detach/new authority clears it. A second
loss on the same binding has a different epoch. Native controls exercise stale
acknowledgements across recovery, foreground and replacement, preserve the
unknown-state message/action, and require acknowledgement to submit no bytes.
Unknown/revoked/unavailable remain the original remote states, never overwritten
by local acknowledgement. This prevents a newly identified risk; it is not
evidence that the earlier physical iPhone report actually overflowed its queue.

The overload control additionally attempts Return, DEL, a committed Chinese edit
and a maximum-size paste while latched and after capacity has returned. Closing
the keyboard is not acknowledgement. No confirmation modal or automatic retry
system is added: declining to press the existing explicit button leaves the
latch in place, including background/reconnect. Unknown, unavailable and revoked
status labels/actions take priority. Stale acknowledgement tokens are exercised
both after a reconnect and after a second loss on the same binding. The original
second control's new C edit now follows the real explicit button action.

## Follow-up mode and oversized-edit RED

Review found two adjacent local risks. The third native row now enables actual
libghostty bracketed-paste mode and acknowledges the loss without a new frame.
It compares the actual core mode and TerminalInput mode immediately afterward.
There is no general clipboard read/write. The previous proposed Simulator
clipboard operation was removed because Simulator host synchronization is not
isolated by UIPasteboard.localOnly. This control does not claim actual OS paste
encoding or clipboard transport coverage. TerminalInput has no existing
string-taking paste entry that could be called without the general clipboard;
no product API is added for this test.

A fourth row accepts a prefix, rejects a 1025-byte committed edit, then attempts
ordinary Return after capacity is available. It must retain the prefix only,
latch the explicit local refusal and preserve the warning. No remote unknown or
revocation is reclassified. The fixed summary now has four rows. Both new RED
properties fail on e37 without a native_error or a fixture-created receipt.

The follow-up repair preserves bracketedPaste only for an explicit same-binding
acknowledgement; ordinary reset/new binding retains its original mode reset.
A local edit beyond the unchanged 1024-byte cap now raises typed inputTooLarge
before staging any chunk and creates the same scoped correction latch. It does
not borrow the generic remote rejected/unknown/refused error boundary. The
existing acknowledgement/button flow is shared, with no changed size cap,
permission, retry, command data or remote lifecycle behavior.
