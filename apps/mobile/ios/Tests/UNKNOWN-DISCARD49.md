# Unknown input and discarded local edits

Baseline: `9741acc64`. These controls use the actual native TerminalSession,
TerminalController, TerminalInput and RemoteTransport pump, with a controlled
RemoteOperations actor. They are not a physical keyboard, real disk/network or
phone result. The original remote PTY/permission controls remain unchanged.

The minimal reproduction submits A then an unsent suffix, gets five genuine
unknown responses through the production pump, and reaches its ordinary
unknown state. No new or longer timer is used. The user then explicitly checks
the original batch; the sixth check returns confirmed. The old pump discards
the suffix but restores ordinary input with no correction notice. A fresh
Return can therefore execute the truncated line.

The new `unknown_discard_requires_correction` row separately checks discarded
text, only a discarded old Return, and no discarded editing. The first two
require the existing correction latch and explicit user acknowledgment before
new edits. The third must remain normally writable. Unknown remains the visible
remote state until the actual explicit receipt succeeds. Neither acknowledgment
nor recovery may replay the suffix or send the old Return. The no-loss control
proves that this is not a new acknowledgment requirement for every receipt.

Native executor command (fresh disposable Simulator, existing original bounds):

```sh
bash apps/mobile/ios/build.sh remote-test
```

Expected RED: only the new ninth row fails its discarded-edit latch/notice
properties, with `native_error=false`. Its no-loss, original-prefix, binding and
original-query properties must remain true. Preserve the failed report; never
re-run to replace it. The fixed-field Python reducer requires every proof when
the row claims success, and retains complete failed rows without payloads.

Pure source-host control:

```sh
python3 -BS apps/mobile/ios/Tests/slow_input_summary_test.py
```

No local Swift/Rust compilation or native RED execution is claimed here. The
owner runs native RED/GREEN and real-device acceptance separately. No release,
TestFlight, system keyboard, clipboard or system recording is touched.

## Minimal implementation

Before the existing unknown transition discards a nonempty unsent queue, it
records the existing binding-scoped InputCorrection. This does not claim the
in-flight input failed, change its number, or overwrite unknown/revoked status.
A later original receipt can restore authority normally, but new input remains
blocked until the existing explicit correction action. No lost editing is
reconstructed or retransmitted. Empty queues create no correction requirement.
The existing reconnect epoch preservation and stale-button guards also apply.

The report distinguishes the original accepted prefix (`accepted_prefix_preserved`)
from the complete new-edit stream (`next_edit_accepted_without_replay`), so a RED
which wrongly admits a fresh Return is not mislabeled as losing the first A.
`original_batch_preserved` checks the actual pump batch identity on all six
controlled receipt calls; it does not claim an ABI-assigned numeric receipt or
a real remote Host result. Those remain the existing independent real gates.

## Native verifier correction after the first real 8/9 result

The original text control enqueued A+b in one MainActor turn, so the production
pump correctly coalesced it to Ab before dispatch: there was no unsent b to
discard. The nonmergeable Return branch really did exercise discarded input.
This is a fixture isolation defect, not evidence that the text-loss protection
failed. The native failure is retained independently; no old assertion is removed.

The corrected three branches use the established controlled synchronous actor
boundary: the backend first records exactly A, then synchronously asks MainActor
to enqueue the suffix before that original Input can return. Separate fixed
booleans prove this handshake for text, old Return and no-suffix controls. A fourth
A+b same-turn branch deliberately retains ordinary coalescing and proves no
correction is required when no editing was lost. The original 5-second budget,
five unknown checks, explicit sixth original-batch check, no replay and all
existing stream/prefix assertions remain unchanged.

The RED snapshot below the follow-up minimal product fix intentionally restores
only the old unknown/session product source. RED and GREEN use byte-identical
corrected native verifier files; their product diff is the original small latch
fix. Neither contains the separate input-timing instrumentation.
