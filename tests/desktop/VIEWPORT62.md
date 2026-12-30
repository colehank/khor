# Narrow VT reachability and normal control lifecycle

Two independently reported normal-use groups share one real private PTY and one
GPUI window. This does not repeat the eight-switch/records-source acceptance in
`VIEWS61.md`. The PTY runs a bounded synthetic program that prints 20 identical
79-column lines, with `VIEW62_LEFT_EDGE` at the left and `VIEW62_RIGHT_EDGE` at
the right, then waits for input for at most 90 seconds. The test sends no input.
No agent, remote device, user history, proxy, metadata mutation, external site,
or global keyboard/focus operation is involved.

The only Rust increment is inside the existing `cfg(feature="qa")`
`SessionView::command`: `viewport62=narrow|wide` calls GPUI's public
`Window::resize` on its own window, to 400×500 or 1024×500. It neither resizes the
PTY directly nor obtains control. There is no `macos.rs`, Ghostty, production
window startup, authorization, deadline or protocol change.

## Separate judgments

1. **Read-only scroll/viewport group.** Public `TerminalInfo` must initially
   confirm 80×24 and no controller. The real grid must have a positive horizontal
   extent at 400px; scoped horizontal scroll must change the actual offset to
   the right within that extent. A wide viewport must fit the whole grid, and
   narrowing must restore the horizontal range and allow another right scroll.
   Public geometry and controller epoch must remain identical throughout:
   observing a narrow window cannot resize the shared PTY. Four own-window
   captures show left, right, wide, and right again after the viewport return.
2. **Normal explicit controller group.** The existing acquire handler must
   confirm control and the existing viewport sizing must fit the narrow view.
   Requests to leave VT for text or records while control is held must execute
   but keep VT/control/geometry. Wide then narrow changes must be reflected in
   actual public terminal geometry and the displayed grid. Explicit release
   must confirm no holder, permit text with input focus, and permit return to
   VT as an observer. A subsequent observer window resize must preserve the
   last actual PTY size. Release does **not** promise restoration to the initial
   80×24: the current terminal size remains shared state until an authorized
   controller changes it. A fifth capture shows the controlled wide viewport.

`readonly.json` and `controller.json` deliberately say `scalar_checks_passed`,
not whole visual acceptance. If the second group fails, the first group's own
observations remain available without cancelling that failure. The combined
`summary.json` is written only after both groups, normal own-window closure,
public End with the original Host's natural exit, owned cleanup, and decoding
all five PNGs. Each convergence retains a 20-second deadline. No business
request is retried; an unresolved Create is queried only via its original
CreateReceipt. Failure cleanup addresses only created process handles or the
already registered Host PID plus its private marker.

**Independent visual gate:** inspect `readonly-right.png` and
`readonly-right-return.png`: the complete fixed `VIEW62_RIGHT_EDGE` label must
be legible. Inspect `readonly-wide.png` for both labels on a line. An offset,
nonblank-cell count, decoded PNG or model text alone cannot prove those glyphs
were painted. The summary explicitly retains `right_edge_visual_review_required`.
This fixture does not yet establish discoverability of horizontal scrolling
for a new user, nor test restoring a nonempty pending input, another viewer,
or a remote controller. If real behavior fails, preserve the result before any
product fix.

## Coordinator commands (macOS native only)

Use one same-source artifact set including Node, Host and desktop. Desktop
needs `qa,ghostty-vt,browser`; browser is only used for the existing own-window
close action and no browser/helper is opened. No editor/task-results required.

```sh
python3 -BS tests/desktop/viewport62_test.py
python3 -BS tests/desktop/views61_test.py
cargo build --locked --release -p khor-node -p khor-session-host
cargo build --locked --release -p khor-desktop --features qa,ghostty-vt,browser
python3 -BS tests/desktop/viewport62.py "$BIN_DIR" "$NEW_PRIVATE_ROOT"
```

The private root must not already exist. Run in an unlocked interactive macOS
session; the fixture does not change privacy permissions or force activation.
Keep raw private Runtime/reports local; public summaries contain only bounded
scalar conclusions, with no IDs, content digests or paths. The native build and
real groups are not run on the source machine; thirteen pure controls and source
format/diff checks do not establish native success.

## Captured-frame correction

The first native run (`vpa62`) failed at the original rightward-scroll check,
after only the left image. Its retained final report was width 400, serial 3,
offset -278 and extent 278, geometry 80×24. This does not establish what exact
frame the failed check saw. Source review confirms the old polling predicate
accepted any offset below -10, including the requested -10000 before layout
clamped it, and then discarded that frame and independently reread the report.
The extracted original predicate's pure RED also accepted the unclamped value
and a partial -48 scroll. Neither is a valid right endpoint.

The corrected poll returns the exact report object only when its finite offset
is **equal to negative extent**, strictly within the positive range. Validation
and saved endpoint scalars use that returned frame, not a later report read.
The left endpoint, wide fit and restored left endpoint are similarly captured
from their actual accepted frames. Image-completion endpoint frames are stored
separately; images remain the independent glyph gate. Controller resize phases
likewise return one exact report frame paired with matching public terminal
geometry/holder state, and save its scalars. The same 20-second polling deadline
is retained; this is frame convergence, not an extra scroll/input/retry. The
original native failure is retained and is not claimed as a product failure.

## Wide fixture budget correction

The retained second native run (`vpb62`) reached the exact right endpoint at
400px: offset -278, extent 278; independent review found the complete fixed
right-edge label readable. At 820px the normal wide layout displayed its 340px
sidebar, leaving a smaller terminal viewport than assumed: offset -146 and
extent 146, while the actual PTY stayed 80×24. The original 20-second
`wide_viewport_not_fitted` failure is retained; this is not evidence that
horizontal scroll or observer geometry preservation failed.

The QA-only wide window is now 1024×500. The production compact threshold and
sidebar width are unchanged (`macos.rs` uses the existing `LIST_WIDTH`,
`LIST_MIN`, `GAP_ROW`; theme desktop list width is 340). Compared with the
measured 820px frame, the extra 204px covers the 146px deficit, but this
arithmetic is not a pass: the real wide frame must still reach **max_x=0 and
x=0**. The narrow window remains 400×500 and must still regain its positive
range and actual right endpoint. Both controller sizes use these same fixed
QA dimensions, with actual public geometry confirmation before checking the
held/mode/release combinations. Because the fixed QA resize size lives in
SessionView's gated command, this correction requires rebuilding the desktop;
it does not change ordinary product layout, PTY sizing policy, or deadlines.
