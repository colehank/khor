# Native batch deadline RED

The independent RED starts on `b6bd5f593`. Keep the four prior native
queue/overload controls. The same
`build.sh remote-test` / `remote_smoke.py` entry reports seven controls under
its unchanged 50-second gate. The coordinator builds/runs on its disposable
Simulator; no physical iPhone, system IME or real slow network is claimed.

`batch_deadline_blocks_late_return` injects a synchronous actor with the real
RemoteOperations boundary into the actual Session, VT engine, UI status and
input pump. One original A and an unsent separate Return are admitted. Receipt
calls take 1.2 seconds; the fourth returns true at about 5.36 seconds with the
actual Swift 0/80/160/320 backoff. The original deadline remains 5000 ms. A sample
after 5100 ms checks unknown/observe; a second sample after 5800 ms checks that
late confirmation did not dispatch the Return and Read still progresses. The
report records the deadline separately from the actual later observation time
and query count. It does not claim a physical touch timestamp or prove precise
within-deadline scheduling from that later sample.

Expected current RED: `batch_stopped_after_deadline=false` and
`late_delivery_did_not_release_queue=false`, with original input present and no
native exception. Explicit revoked/stale-Task responses and replacement binding
are separate positive scope controls; old callbacks must not retire or enable
the replacement. None of these controlled replies is a real network permission
result. The existing remote PTY/revocation gates still run independently first.

The next implementation needs one monotonic batch token/deadline covering Input
and subsequent receipt progress, explicit original-number recheck after expiry,
and fencing for foreground, authority, binding and delayed replies. A UI timer
alone is insufficient: RemoteClient currently updates pending to zero on a late
native response, and checkReceipt then returns true locally without a fresh
query. That boundary requires its own original-number/ABI regression before a
production fix is called complete. No automatic Input retry or synthetic echo
is permitted. Existing Android selected-connection/ownership/touch controls do
not cover this cross-network confirmation deadline.

Source-only controls:

```sh
python3 -BS -m unittest discover -s apps/mobile/ios/Tests -p slow_input_summary_test.py
bash -n apps/mobile/ios/build.sh
```

## Completion evidence, not absence-of-input inference

The incremental RED now has seven native controls, still in the original 50 s
runner. It separates two deadline cases. In the late case, each controlled
receipt records its original synthetic number and actual start/finish monotonic
time. Success requires at least one true completion that began before 5000 ms
and finished after it, a preserved original number, continued unknown/observe
after that completion, and no following input. A future implementation that
never enters/completes the late query cannot turn this control green merely
because no Return appeared. These numbers belong to the controlled native
actor; real Rust original-number receipt/effect proof remains in the independent
ABI/Runtime fixtures, not fabricated by this test.

The second case returns four false receipts within the original window; its
next 640 ms backoff would put a fifth query beyond the deadline. Success requires
exactly four starts/completions before expiry and zero overdue query starts.
It does not require a late completion. Both cases record at least 5800 ms of
observation, retain the original 5000 ms budget, count local pending-zero
shortcuts separately, and require that a late result did not restore control.
Successful capture requires the corresponding numeric/boolean proof; failed
or incomplete native rows are copied unchanged rather than relabelled success.
No receipt number, arbitrary payload or identity is exported.

## Implementation candidate

The Swift pump now creates one monotonic five-second batch before its actor
call. A scoped timer disables further input without clearing the terminal.
Both sides of every receipt await check that original deadline and binding;
an impossible next backoff is not started. An explicit user check can still
query the original number, but queued edits were already removed and are never
replayed. Reconnection does not create another automatic batch window.

RemoteClient retains the last batch's original number independently of the
native pending flag, so a late delivered reply cannot turn a later explicit
check into a local pending-zero success. Only a subsequent new Input replaces
that evidence. Actor dequeue computes the remaining budget from the absolute
Swift deadline. The bundled local ABI accepts optional `within_ms` on Input,
Receipt and Read, including Task validation in that shortened operation; old
callers omit it and retain their existing behavior. Explicit null follows the
existing optional-field contract and means absent. This is a bundled local ABI
addition, not a public terminal protocol change or a compatibility fallback.
Rebuild the Rust static library and Swift app together; do not reuse an old
static library with the new Swift calls.

Rust controls cover old JSON, invalid budgets, Task/receipt shared time, final
acceptance after a decoded delivered reply, original-number reconciliation,
unsent versus admitted input, and preservation of typed authority errors.
Source formatting and the five Python schema controls were checked locally.
Rust compilation, Swift compilation and the native control run remain
the coordinator's remote validation; no native green is claimed here.

The follow-up has eight native controls under the same 50 s gate. The late
case additionally reconnects after expiry and requires an accessible unknown
state, then an explicit, completed original-number query before control can
return. Its original automatic query count is separate from the explicit query
count. No queued Return is replayed. The infeasible-backoff case additionally
proves that Read uses the remaining budget while that original window is live;
after expiry output remains independently readable on current authority.

The eighth case completes a true controlled receipt while inactive: it must
not enable the retired UI binding. Foreground recovery must perform another
original-number lookup after reconnect, preserving the original authority and
discarding queued edits. These are actual Session lifecycle/pump controls with
a controlled actor, not physical lock-screen, network-path or iPhone evidence.
The four retained controls include a maximum-size paste payload, a UTF-8 Chinese
commit, controls and accepted-prefix order; SimulatorTests retains its UIKit
marked-text boundary. No system clipboard is read or written.

## Explicit Simulator journal retention

On the authorized acceptance/build host, use the existing explicit mode:

```sh
bash apps/mobile/ios/build.sh remote-device-qa-test
```

Only that mode passes `--device-qa` to the existing remote runner. Before its
owned Simulator is terminated/deleted, the runner requires and saves the
synthetic App's `device-qa.json` and `device-qa-capture.json` beside its existing
evidence. Ordinary remote-test and all manual iPhone/device-qa workflows retain
their prior requirements. No physical device or user container is inspected.
The existing 50 s wait, eight native controls, one real Shell effect, authority
withdrawal and cleanup stay unchanged.

The source must be an owned single-link regular file opened without following
symlinks, at most 65536 bytes. Duplicate keys, unknown/body fields, invalid
enums/types/bounds, excessive rows and empty/missing snapshots fail explicitly.
The shared offline `device_journal` validator owns the content-free schema.
Only validated fixed fields/counts/times are written, exclusively with mode0600;
an earlier artifact is never overwritten. Native failure remains primary: a
valid bounded snapshot is retained when possible, otherwise a fixed capture
failure category is saved without raw rejected text. If native acceptance
passed but required capture failed, that distinction is recorded and the runner
still fails its explicit capture requirement.

The snapshot includes the real remote section and controlled-actor sections.
It may be rotated, sampled or older than the latest asynchronous flush. It does
not establish original receipt identity, dispatch association, physical route,
key-to-pixel latency or complete history; the original executor receipt/effect
proof stays independent. The metadata labels it owned-Simulator/synthetic and
snapshot-only. This is not phone performance evidence.

Pure controls (no App, Simulator, network or product process):

```sh
python3 -BS -m unittest discover -s apps/mobile/ios/Tests -p device_qa_capture_test.py
python3 -BS -m unittest discover -s apps/mobile/ios/Tests -p slow_input_summary_test.py
python3 -BS -m unittest discover -s tests/mobile -p test_device_journal.py
bash -n apps/mobile/ios/build.sh
```

The frozen capture RED is `ae0c49d14`: two precise failures plus the ordinary-mode
positive. Its candidate has seven capture controls, six slow-summary controls
and five shared-schema controls passing source-only; native execution remains
the coordinator's separate validation.
