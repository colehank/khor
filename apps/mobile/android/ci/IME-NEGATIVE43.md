# #174 initial input-connection failure, 2026-12-30

This is a source-only diagnostic increment on `7d40733a4`, not an emulator
pass or a root-cause fix. No input retry, re-pin, editor restart, time extension,
freshness relaxation or keyboard visibility exception was added.

The private `emulator174c.txt` real failure occurs at `keyboard-tree-ready`
before any a/b/space click. Initial tree one took 671.717 ms; tree two took
5189.786 ms with 4190.68 ms still in the original window. Its post-tree state
has focus/active/accepting true, visibility false, zero bytes/events and
resume=1/pause=0/stop=0. Crucially it has 3 editor creations, 2 retirements and
2 close callbacks, and the existing opaque served-TerminalInput identity guard
reports `input-connection-changed`. This is not merely a visibility fluctuation.
The failed gate is correct and remains a failure. A slow tree read alone does
not identify the cause of the connection replacement.

The preceding real `emulator174b.txt` accepted key observations had 2 editor
creations, no retired/close callbacks and the original identity confirmed.
That earlier pass is a comparison, not evidence that retrying the new failure
fixes anything. Coarse lifecycle counters exclude a known pause/stop/resume
transition here; they are not permission to ignore actual object replacement.
The activity already rejects recreation and the owner/instance/focus checks
remain in force.

## Source paths checked

`TerminalView.resetEditor` is reached by authorization establishment, explicit
hold, clear/lifecycle/revocation and output-sink failure. It creates a new
editing scope and calls IMM restart as before. `onSizeChanged` does not reset
the editor. `onCreateInputConnection` intentionally returns independent
candidates in one scope; reusing one object to make the gate pass would allow
closing an abandoned candidate to retire the still-served input connection.
That safety property is retained.

The instrumentation observer performs waitForIdle, cache clear and window/tree
reads. The queried path contains no tap, input restart or new automation
connection. The current log does not distinguish app-initiated scope reset
from IMM/Gboard-driven connection recreation, so no specific cause is claimed.

## Minimal added evidence

The existing optional integer-only input observer gains four bounded reset
reason counters: authorize, hold, clear and sink failure. Existing operations,
order and fencing are unchanged; no observer is installed in production.
The owned SystemImeActivity reports those counters alongside its existing
create/retire/close counts. The gate records the first focus-ready state and
each post-tree context, including successful ones, so a replacement can be
compared with the immediately preceding observation.

Timing output adds independent bounded flags since focus-ready for input
object change, lifecycle change, authorization-scope reset and visibility
change. Missing counters are unobserved, never zero. Opaque object values,
activities' private instance values, text, tokens and raw dumpsys data remain
unreported. These flags only explain a decision; none can authorize a click.

Next real run must retain the failed reason when an object changes. Compare
reset counts and create/retire/close changes between focus-ready, first tree
and failed second tree. An unchanged authorization scope with new object and
close callbacks points to a different class of trigger than app reset, but
still needs actual runtime evidence before fixing it. A scope reset requires
fixing its triggering operation while retaining old-scope retirement. A mere
visibility transition with the exact same owner/object/scope remains pending
under the unchanged original deadline and still requires fresh stable trees.

## Positive and negative controls

Both direct and discovered Python suites now contain 55 tests. New controls
separate visibility-only pending from real object replacement, assert no
re-pin or extra ADB/tap, keep lifecycle/scope flags independent, and reject
unknown/out-of-range diagnostic fields. Existing wrong input, changed owner,
changed instance/lifecycle, lost focus, stale tree and post-click no-retry
controls remain intact.

```sh
python3 -BS apps/mobile/android/ci/system_ime_test.py
python3 -BS -m unittest discover -s apps/mobile/android/ci -p system_ime_test.py
```

These are pure controls; no Android build, ADB or emulator was run locally.
The coordinator must build the aligned APK and execute the existing same
real system-IME CI command with the original budgets. Do not label a rerun
pass as a root-cause fix. Product behavior is not changed based on this
incomplete trigger evidence.
