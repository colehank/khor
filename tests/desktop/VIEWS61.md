# One existing PTY, one window, three retained views

This normal local-use acceptance supplements `records.py`; it does not replace
its cold-source, manual refresh, owner reassociation or actual withdrawal gates.
It creates one private Runtime/Host session, one bounded synthetic PTY program,
one explicitly configured read-only observation using the existing adapter,
and one GPUI window. The first text, VT and records renders are captured through
the existing own-window image API and decoded after process cleanup; no desktop
screenshot is taken. No model, external site, proxy, metadata edits, device
inventory, global key/focus events, or user history is involved.

The same program receives `run` once through the real desktop line input, writes
normal output and source records for 120 ticks at 250 ms intervals (30 seconds),
and records any duplicate/unexpected input. Each text → VT → records → text →
VT → records transition must observe actual tick progress while that job is
still running, the same desktop/Host/PTY PID and session generation, and the
fixed unsubmitted draft. Text, VT and record scroll positions must survive the
return. VT must be the real libghostty-vt engine and contain nonblank cells.
The record adapter is an explicitly identified synthetic interoperability
fixture, not a live agent or ACP-session integration.

The QA `refresh_view` field orders the **existing** Node/session refresh dispatch
before the **existing** mode handler in one callback. Its scalar witness proves
both refresh operations were pending at dispatch; it does not prove simultaneous
physical disk I/O. Draft evidence is equality to one fixed synthetic literal;
no content or reusable content digest is exported. Returning to records waits
for a fresh causal lease/snapshot, respecting the product policy that hidden
records are not immediately painted as current. Manual refresh retains the
visible confirmed body; explicit public `CliObservationWithdraw` must instead
clear it. Switching back to the same terminal must still show running work.
Returning once more to records must not revive the withdrawn source. Observation
withdrawal does not claim execution-authority revocation or device replacement.

## Source-only checks

```sh
python3 -BS tests/desktop/views61_test.py
git diff --check
```

Ten pure controls reject idle/completed work, a second input, lost draft,
wrong process/window/generation, stale command evidence, lost focus, fake VT,
and visible/retained records after withdrawal. They do not launch any process
or establish a GUI pass. The script polls only its own private report/status
files, with a 20-second bound per convergence and no business retries. An
unconfirmed Create is resolved only through its original CreateReceipt.
The producer has a separate 90-second maximum lifetime; a job that finishes
before the view checks cannot pass. Failure cleanup uses only owned process
handles or the already registered Host PID plus its private session marker.
A normal pass additionally requires the original Host to exit after public End
without a cleanup signal. It never searches unrelated process contents.

## z9 native acceptance (coordinator executes)

Build Node/Host and desktop from the **same candidate**, or use a matching
already built artifact directory. Desktop is currently supported on macOS;
this is not an iOS simulator, Linux GUI or Windows GUI result. The `browser`
feature is used only for the existing own-window `close_workspace` QA action;
no browser or helper is opened. `editor` and `task-results` are unnecessary.

```sh
cargo build --locked --release -p khor-node -p khor-session-host
cargo build --locked --release -p khor-desktop --features qa,ghostty-vt,browser
python3 -BS tests/desktop/views61.py "$BIN_DIR" "$SOURCE_DIR" "$NEW_PRIVATE_ROOT"
```

`NEW_PRIVATE_ROOT` must not already exist. Use an unlocked interactive macOS
session and an unused private directory; the driver does not change system
focus policy or request privacy permissions. It requires its own focused view
at each checkpoint and reports failure rather than activating repeatedly.
`summary.json` contains only bounded scalar conclusions. The private Runtime
and window reports remain in that directory for the coordinator's review;
do not publish their paths, identifiers, raw records or command contents.
Native compilation and actual single-window acceptance remain unverified on
the source machine. A test failure is retained, not retried into a pass.

## Initial report compatibility

The first native run (`view61a`) failed before any workload input or QA command:
the serial-zero report legitimately had `active_session: null`, and the driver
incorrectly called `.get()` on it. That result is retained as a harness failure,
not a product or three-view result. The driver now treats only an initial null
session as not ready under the unchanged first 20-second deadline. Every
non-null session must match the session/generation/Host/PTY already created by
the public owner request. After the first confirmed session report, any null or
missing active session immediately fails, including command/image polling;
it cannot be silently retried as startup. Malformed non-null values or an
unrelated scope also fail. No Rust or product behavior changes are required.
