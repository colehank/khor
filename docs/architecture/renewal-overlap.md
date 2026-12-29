# Idle renewal and foreground command overlap

This isolated QA.1 investigation preserves ADR 0012: 15 seconds is a heartbeat
trigger, not an authorization expiry. The original 300-second/256-wire segments,
30-second idle bound, five-second request budget, current grant/view/generation
checks, explicit rejection and no-input-replay rules remain unchanged.

## Evidence and current behavior

The d34 synthetic original-PTY run submitted one Read after an address change.
The last successful reply to that submission was about 16061.6 ms. EOF arrived
4212.5 ms after submission; the independently captured last pre-reply deadline
span took 4573 ms. Its start therefore predates this Read by roughly 361 ms,
consistent with an already-running idle KeepAlive, not the Read's own request.
The downloaded summary does not itself identify that span's operation, so this
is source-and-timing evidence requiring independent reproduction, not a claim of
an observed Read dispatch. No raw identity, address, content or private path is
published here.

All four CLI terminal loops (peer native/fallback, explicit peer forwarding,
route and task) await `keep_alive().await?` without polling input. A complete
command or EOF arriving during that wait cannot proceed; a renewal transport
error exits the entire controller. An explicit false reply instead disables
background heartbeat and retains the view, subject to every subsequent current
authorization check. Desktop and mobile have synchronous pre-operation renewal
as well, but this change does not touch those entry points or their UI.

## RED controls

The RED extracts the exact serial renewal await into the shared
`terminal_input::renewal_or_input` boundary and routes all four existing loops
through it. It still does not poll the input future and preserves production
behavior, errors and messages. Deterministic paused-time tests require a queued
Read and EOF to make progress while renewal remains pending; both are expected
red. Completed false and error results must continue to win and no renewal may
be retried. The GREEN must prioritize an already-ready renewal outcome before
interrupting a still-pending renewal, so known denial/error is not hidden.

The Host test
`cancelled_keep_alive_stream_must_preserve_original_connection_and_view` uses
only the existing private in-process Lab and authenticated loopback connection.
It attaches a synthetic view, holds only that Lab Host's IO semaphore, sends one
safe KeepAlive, observes an actual progress frame, resets/stops exactly that
owned stream, and confirms the STOP reached the real original server connection.
No Shell, user data or system-wide process/network control is involved. It then
requires that original connection and view to survive. Current Host reply/
progress write errors escape its serial serve loop and close the connection,
so this assertion is expected red. Cleanup runs before the final assertion.

Run the CLI unit test binaries (peer/route/task, appropriate existing features)
with filter `terminal_input::tests`, and the Host library test binary with filter
`cancelled_keep_alive_stream_must_preserve_original_connection_and_view`.
Mac remains source-only; RED compilation and real execution are independent.

## Cancellation boundaries still requiring a safe implementation

Network `Streams::drop` resets the unfinished request direction and stops the
response direction, releasing only those stream resources. Client exchange
cancellation clears previous business evidence and conservatively consumes its
wire count; it does not fabricate a renewed lease or replay an operation.
However, Host currently promotes STOP/write failure to whole-connection failure.
Simply dropping KeepAlive is therefore not yet a safe same-connection solution.
Only a definitely cancelled, already-identified, side-effect-free KeepAlive may
qualify for a narrow Host exception. Business/protocol errors, revocation and
malformed/unknown requests must retain their existing rejection/exit behavior.
Cancellation before the server can identify the complete request is a separate
boundary; it must not be relabeled as a safe KeepAlive on guesswork.

Letting renewal finish while independently driving foreground work is another
option, but the current client owns mutable state and the Host serializes streams
on that terminal connection. An actor or owned renewal snapshot would need to
preserve one identity, lease/receipt state and current authorization; that is a
larger design than a select around the existing future. Merely queueing stdin
while waiting does not give Read its original five-second response opportunity.
No error-swallowing, blind renewal retry, fresh controller, lease extension,
changed command deadline or WriteReady/Input resend is authorized by this RED.

## GREEN: request-specific ACK gate and narrow cancelled-renewal response handling

The shared CLI chooser now reads complete commands while renewal is pending.
Already-ready renewal success, denial or error wins a tie. A command is buffered
once with its original submission instant; until the exact renewal body **and
FIN** are acknowledged it cannot cancel that renewal. If renewal finishes first,
the buffered command is returned once with the same deadline. If the five-second
command deadline expires, it fails; no new budget or resend is created. Once ACK
is confirmed the pending renewal future can be dropped and the command dispatched
once through the existing authenticated action/WriteReady/receipt paths. EOF is
an explicit whole-controller close, so it can cancel without preserving a view.
Partial JSON, command-size/count limits and stdout framing remain unchanged.

`RequestAck` is fresh per exchange, non-reusable and read-only to callers. Only
the existing QUIC `SendStream::stopped() == Ok(None)` transition marks it ready,
after write_all and finish. It is neither a successful business reply nor a lease
or permission. It is driven for this explicit observer even on non-automatic,
unframed direct connections; ordinary exchanges with no ACK observer keep their
existing lifecycle. Inner peer-relay QUIC uses the same target identity and ACK
lifecycle; forwarding alone cannot manufacture target ACK. No fallback candidate,
endpoint, protocol field, retry, background actor or new dependency is added.

A fully ACKed FIN has completed its send stream; dropping the request future
cannot RESET that already-completed request direction. STOP still cancels the
response direction. Host therefore preserves the connection only when all of:
(1) it has fully decoded/validated a KeepAlive with renewal intent; (2) an actual
progress/reply write failed; (3) the response's nonblocking stopped observation
confirms the existing client's STOP code; and (4) the original wire budget is not
exhausted. It then waits for the next stream normally. Each stream consumed its
normal budget; malformed/unknown requests, business streams, errors unrelated to
response writing and deadline failures retain the old exit behavior. No blanket
stream-reset swallowing or busy retry is introduced. An issued renewal might
already have committed before cancellation, but the client never invents a lease
receipt, and every subsequent action still reauthorizes its original grant/view.

The four CLI entry points pass the original command deadline through thin
shorten-only wrappers to native, selected-route, fallback and explicit-forwarded
actions. Existing foreground grace and permission contracts are unchanged; none
may restart the five-second request budget after queued renewal time. Desktop,
mobile and SSH code are untouched.

New real loopback controls verify ACK before any application reply on a
non-automatic connection, cancellation before server application reading without
request RESET, retained original allocation/view, denied WriteReady after in-flight
revocation, and unchanged failure of a stopped business response. The CLI tests
cover known-result priority, no-ACK refusal, expired queued commands, preserved
queued deadlines and one future/one cancellation. Existing lease expiry, original
grant fencing, writer replacement, quota and input-receipt tests remain required.

Run `terminal_input::tests` in each CLI unit binary; `request_ack::tests` in the
network library; the Host original cancellation RED plus filters
`acknowledged_renewal_can_cancel_before_any_reply`, `cancelled_renewal_cannot_hide_revocation`
and `stopping_a_business_reply`. Then repeat the independent original-PTY idle
address-change scenario and lifetime/partial-stdin/legacy/revocation controls.
No Rust build was run on Mac; remote compilation and actual outcomes remain
independent acceptance. No vendor, cryptography, permissions, grant TTL, wire
limit, idle threshold, network deadline or unknown-input replay rule changed.

## Explicit SSH idle follow-up

The independent ssh-idle36 RED freezes SSH's serial renewal await and its old
receipt-time budget reset. `peer_ssh::idle_tests` exposes blocked EOF and a
non-identical admitted deadline. The follow-up GREEN reuses the same input/ACK
chooser; no SSH framing, process, protocol or admission changes are made.

SSH carries the same authenticated inner QUIC TerminalClient through the same
Host terminal gateway. The original inner body+FIN ACK therefore has the same
meaning, even though automatic route recovery is disabled. SshTerminal's bounded
renewal watches its existing Owned.closed concurrently; carrier EOF or its fixed
until wins a tie. Cancellation drops only the renewal future, not the carrier.
SSH Read preserves its existing closed driver via read_before; other commands
use the same shorten-only act_before. Command admission, local result envelope
and publication all retain the original admitted instant. Fixed Host ssh_scope
and Owned expiry remain unchanged. Explicit denial, EOF, unknown input outcomes
and no-replay behavior retain their original treatment.

An isolated Admin/owned-stream test holds only its private Host IO, confirms the
actual inner request ACK before any renewal reply, cancels, then requires the
same inner connection and original writer view. It starts no OpenSSH process or
external service. Run `peer_ssh::idle_tests` and
`ssh_idle_renewal_ack_cancellation_keeps_same_inner_view_and_fixed_carrier`, plus
existing SSH expiry/IO/permission/unknown-input tests. Mac validation is source,
rustfmt and diff only; Linux compilation/RED-to-GREEN and actual SSH remain
independent acceptance.
