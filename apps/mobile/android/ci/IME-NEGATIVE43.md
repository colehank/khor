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

## Independent first-editor layout race (and43z)

The later real run failed earlier than the input-connection replacement:
`focus-and-ime`, before the first actual editor touch. The owned foreground
window was `[0,16,1080,2416]` and its unique TerminalView was
`[0,3,1080,2403]`: same width/height, 13-pixel vertical translation in the
startup animation. The previous observer read the two geometry sources while
they were moving, and `prepare_editor` immediately treated that one sample
as a final touch target. No keyboard key had been touched and no IME input
object had yet been pinned. This is separate from the later real connection
replacement above; that guard remains unchanged.

RED commit `d46b913f2` was independently reproduced: one startup-wait error and
one missing instance-proof failure, other negatives green. The new test-only
observer pins the initial public accessibility node and focused window ID
privately. It exports only `editor_identity_confirmed` and `window_focused`,
never raw node/window identities. A changed instance/window fails. This initial
phase ends once any keyboard or readonly query begins, so it cannot authorize
an after-key retry.

Only request `editor` with the same focused owned window and enabled/visible
TerminalView may return `editor-startup-layout`. The two bounded nonempty
rectangles must have exactly the same dimensions and horizontal edges, with a
nonzero vertical difference no greater than 16 pixels and no higher-window
coverage. This status never supplies a touch point. General overflow, changed
dimensions, larger/horizontal shift, malformed bounds, foreign instances,
ambiguity, disabled/invisible nodes, overlays, other display, touch exploration,
readonly requests and IME keys retain immediate failures.

The script observes fresh reports within the existing absolute outer deadline;
it does not restart a budget or perform a click to settle the view. The first
accepted touch requires two identical fresh `key-ready` trees, each passing the
original strict inside-window/provider/display/visibility checks. Geometry can
only settle within the same small vertical envelope from the first observation;
a changed rotation or general movement fails. Before every query and the one
actual touch, the existing activity report must still be in its initial
zero-input, same-lifecycle, non-readonly stage and the expected Activity must
still own focus. Initial input can never be resent or accepted after a lifecycle
change. Readonly and keyboard key flows do not use this startup exception.

One fixed `editor-readiness-timing` record includes observation count, pending
startup count, elapsed/remaining time and deadline exhaustion, so waiting is
measured instead of hidden by a blind sleep. Query polling waits on measured
geometry and never assumes elapsed time alone means readiness. No system
screen capture, extra key injection, IME setting change, product geometry or
InputConnection acceptance rule changed.

Both direct and discovered pure suites now contain 60 tests. They include
same-instance animation -> two strict stable frames, unconfirmed-instance
refusal, general overflow and keyboard/readonly rejection, unchanged absolute
deadline, and changed-rotation/geometry controls. The coordinator must still
compile the aligned owned probe and run the original real emulator gate; no
Android compiler, ADB or real emulator was used in this source-only increment.
