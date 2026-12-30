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

## Default-engine return-scroll evidence

The retained `viewsg62` run used the ordinary default Ghostty QA artifact and
failed at serial 12, `records_scroll_changed_on_return`. Its final visible,
confirmed record page had y=0, max_y=9423, cursor 111, 11581 bytes, no read or
reload pending, and the original program was still running at tick 9. The old
driver saved only a negative requested offset, without its contemporaneous
extent or a stable-layout premise. The final large extent cannot retrospectively
prove what the original saved frame contained. This result remains a real
failed run, not reclassified as a successful test or a proven product defect.

The driver now reads each report and its revision from the same file handle,
rejecting a file changed during that read. Before the one record-scroll command,
two distinct fresh completed/visible reports must have at least 128px of real
extent. After that command, two distinct fresh completed reports must both show
exactly -128 within their actual extent; these exact frames are saved as safe
scalars in `record-scroll-before.json`. Content may grow while work continues;
its extent is not required to stop growing. No arbitrary sleep is added.

On return the driver does **not** wait for the desired offset: it captures the
first two fresh completed, visible and scrollable layouts, writes them to
`record-scroll-returned.json`, then requires both to equal the established
before offset. A zero offset followed by recovery is still a failure. All
polls retain the original 20-second deadline. The switch's readiness and actual
work progress now return the same report frame used for validation. Existing
manual refresh, source withdrawal, draft, process, input and image gates stay.
There is no Rust/product change. Seven pure frame controls supplement the existing
suite:

```sh
python3 -BS tests/desktop/views61_scroll_test.py
```

A plausible product boundary remains for independent confirmation: reactivating
records suspends the old lease and hides its body pending a fresh snapshot;
an empty intermediate body may clamp the retained scroll range to zero. Only
stable before/returned frame evidence can distinguish that from the old
premature-scroll fixture assumption. No change to that policy is made here.

### Confirmed product case and narrow candidate

The coordinator's `sa62` run established the missing premise: serial 9 had two
fresh completed frames at cursor 109/110, y=-128, max_y=9295; serial 12 had two
fresh completed returned frames at cursor 112/113, y=0, max_y=9487. Both sides
were visible/confirmed with no read/reload pending, and the draft remained.
That is retained as the product RED. The strengthened Python gates are unchanged.

The product candidate remembers one presentation-only intent when leaving an
active confirmed visible source: exact binding, vertical offset, and whether
it was following the end. The normal lease suspension still hides old contents.
Only a fresh confirmed visible stream with that exact binding may consume the
intent. During the render that constructs the fresh body, GPUI's existing
prepaint computes the new content bounds and clamps the requested offset;
`scroll_to_bottom` uses those actual new bounds for end-following. There is no
new timer, I/O, reader, access grant, or stale-body visibility. Repeated hides
before a fresh body arrives retain the original intent rather than remembering
the empty layout's zero. Existing epoch checks continue to reject old replies.

Pointer/key interaction or scrolling in this record view cancels the pending
restoration and its old end-follow request. Explicit withdrawal, binding change,
retirement, or explicit reset drops the intent. Inactive or unconfirmed views
cannot apply it. A shorter newly confirmed body is bounded by native layout,
not fabricated old content. Native return acceptance remains pending until the
coordinator reruns the original script; the candidate is not declared green
from source-only checks.

```sh
# z9, same-source native binary unit checks and ordinary default engine GUI:
cargo test --locked --offline -p khor-desktop --features qa,browser \
  --bin khor-desktop record_scroll_
python3 -BS tests/desktop/views61.py "$BIN_DIR" "$SOURCE_DIR" "$NEW_PRIVATE_ROOT"
```

The four Rust tests cover exact binding/version/generation/native identity,
confirmed/active/blocked eligibility, native end-follow intent, invalid positions, and user-interaction cancellation without changing the
ordinary follow policy when no restoration is pending. They require the macOS binary test target and were not compiled on
the source machine. Existing actual withdrawal and manual refresh gates remain
part of the same GUI acceptance; do not substitute only these units for it.
