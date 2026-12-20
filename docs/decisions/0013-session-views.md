# 0013 · Bind terminal input to the server sequence and the original intent

Two independent local controllers can submit the same sequence and identical
bytes through the original Input operation. The original protocol intentionally
recognizes them as one request. A desktop window needs to distinguish two user
intents, without choosing sequence numbers from client clocks or replaying bytes
when a reply is lost.

The existing Host now offers `highwater + 1` and an independent opaque nonce through
an explicit `WriteOffer` operation. This query does not advance the fence, reserve
a writer, create a receipt, start a process or write files. `InputOffered` binds
that offer to a caller intent and exact payload. Acceptance advances the existing
durable highwater and uses the existing bounded receipt/PTY writer. The offer
rotates on acceptance of either an original or offered input. Busy, stale offers,
noncanonical number aliases, mismatched intents and payload conflicts are refused.

Two windows with the same offer and bytes but different intents have one winner.
A duplicate of the original intent only returns its original receipt. An intent
already present in the bounded window cannot move to a new sequence. Once a
receipt ages out, the original sequence remains fenced. The controller retains
an immutable original sequence/intent/payload and queries `ReceiptOffered` when
the outcome is unknown; it never allocates another number or resubmits bytes
automatically. A user-confirmed new input uses a new intent. `delivered` means
PTY write/flush and durable receipt completion, not command or agent completion.

## Authorization and compatibility

All operations retain the original cookie and exact Session/generation checks.
The local cookie belongs to the private Runtime directory's OS owner and grants
full local control. An offer is admission state, not another authorization grant
or an exclusive controller lease. Network controller leases and Trust grants
retain their own write checks. No new operation is exposed by the remote terminal,
guest/sharing, Resource Graph or plugin adapters. Original Read/History outputs
have no offer data. Any future remote exposure must explicitly validate current
write authority and controller ownership before obtaining or consuming an offer.

Original operation response shapes stay unchanged. New operations have distinct
typed responses, so an old Host rejects them and the view remains read-only;
there is no fallback to an original Input. Original Input and Receipt operations
cannot claim an intent-bound record. The same bounded disk record has an optional
intent binding, with its original top-level state fixed to `intent_bound`.
An older Node reading that record after Host exit cannot report it as delivered;
current Nodes recover only the matching original intent. Ordinary legacy records
keep their original three fields and state semantics. No second transaction log,
authorization store, client clock or client-side allocation lock is added.

## Reproducible boundary

```sh
cargo build --locked -p khor-node -p khor-session-host
python3 tests/runtime/offers.py target/debug/khor-node target/debug/khor-session-host NEW_PRIVATE_FIXTURE
```

This uses a real isolated `/bin/sh`, independent simultaneous TCP callers, exact
side-effect counts, conflicting payload/intent and legacy-alias refusals, Node
restart and post-Host-exit receipt recovery. It also verifies original response
schemas contain no offer. CI runs it beside the existing Runtime checks. Cross-
version binaries and window continuity are independently reviewed before the
complete P4.2 UI is accepted. Existing receipt capacity and resource budgets stay
unchanged. No agent identity is inferred from a shell, process name or history.
