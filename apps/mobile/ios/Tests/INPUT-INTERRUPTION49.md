# Unsent editing at disconnect and pre-offer refusal

Baseline `1c862b2cf`. These two additional native controls use the actual
TerminalSession/RemoteTransport/TerminalController/VT path and a controlled
synchronous RemoteOperations actor. They are not real networking, filesystem,
phone or physical keyboard results. The nine existing slow-input controls and
the original real PTY/revocation gates remain unchanged and independently required.
The existing 5 s input and 50 s test bounds are unchanged.

The disconnect control first receives and delivers exactly A on the controlled
writer, holds its original return while MainActor queues a text edit or Return,
then revalidates or backgrounds the original Session. It requires fresh explicit
revalidation and an actual original-batch receipt before control can return.
The definitely unsent suffix must be discarded without replay and protected by
the existing correction action. An empty queue must not create a correction.
A replacement attachment (even the same numeric authority) is a different
binding and must inherit no old correction or authority. Old note/ack/send
callbacks cannot change it. Revocation must clear everything and prevent writes.

The pre-offer control seeds one confirmed P, receives A as an attempted edit,
queues a suffix while that actual call is held, then explicitly rejects A before
any offer or effect. P is the only effect until a genuinely new user edit after
correction. Text/Return suffixes and the rejected edit with no suffix all require
a correction before a fresh Return can execute P. The existing inputRefused UI
must remain until real revalidation; the correction action cannot restore
permission. Actual unknown, revoked and stale replies stay in their existing
fail-closed categories, with no replay or implied confirmation.

Run on the native owner's isolated build/Simulator host:

```sh
bash apps/mobile/ios/build.sh remote-test
```

Expected RED: the nine original rows still pass; the two new
`interrupted-input-controls.json` rows fail local loss latches without
`native_error`. Explicit revalidation/unknown/revocation/new-session negative
controls must remain valid. Failed rows preserve the complete fixed boolean
proof dictionary. The helper requires both new rows before accepting PASS,
retains reports before Simulator termination, rejects secrets/types/missing
proofs and never overwrites old evidence. All commands are synthetic; no system
keyboard, clipboard, screens or user text is touched.

Source-only:

```sh
python3 -BS apps/mobile/ios/Tests/interrupted_input_summary_test.py
python3 -BS apps/mobile/ios/Tests/slow_input_summary_test.py
```

Only the Session's own synchronous old-to-fresh lifecycle is eligible to carry
correction state. This is a local editing-loss notice, never an authorization
proof or input-result assertion. Ordinary detach/new attachment and revocation
reset it. Unknown original delivery remains unknown and must be queried using
its original batch; neither acknowledgment nor reconnect resends anything.
Native RED/GREEN, compilation and real-device testing are owner-run; no local
compilation, deployment, release or push is claimed.

## Minimal implementation

The private Swift transport contract adds a synchronous local queue observation,
with a no-queue default for transports without pending edits. RemoteTransport
answers only for the exact currently bound epoch. TerminalSession consults it
inside its own successful suspend/revalidate transition before retiring that
binding, and carries the existing correction epoch through the fresh binding it
creates. It does not inspect permission files, add RPC, cache authorization or
accept a delayed old-binding observation. The public late-note guard remains
active-and-exact-binding. Detach, attach and revoke do not use this path.

The existing pre-offer failure branch records a loss notice before clearing a
nonempty unsent queue; for the explicit REJECTED code it also protects the
definitely unsubmitted current edit when no suffix exists. It preserves
inputRefused until ordinary revalidation succeeds. Unknown delivery still uses
the original receipt flow, while revoked/stale still retire the Session.
Acknowledgment only unlocks future local editing after real control authority
has returned. It never sends a key, restores authority or retries a request.
