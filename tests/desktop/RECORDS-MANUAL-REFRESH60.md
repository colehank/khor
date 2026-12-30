# Real manual records refresh: independent RED

Base: `b2c1fdd3b`. This adds the normal **重新读取来源** button's existing
synchronous handler to the existing QA command path, only while the same
records view is open. `records_refresh=true` invokes that exact `reset` method
on the real GPUI entity; it does not fabricate a record reply or change the
normal reset implementation in this RED commit.

The QA wrapper retains only the immediate before/after outcome: the consumed
serial, visible/confirmed/retired flags, fixed synthetic marker presence, body
length, and same-focus/same-scroll booleans. Recording inside the synchronous
handler prevents a fast later reply from hiding a real intermediate body clear.
No arbitrary text or text digest is exported. Ordinary builds have no wrapper,
command or report field. Rendering and authorization are unchanged.

The existing records fixture first waits for the affected views to be genuinely
confirmed, then invokes this handler once. It requires the original body marker
and length to remain visible immediately, an actual replacement load to begin,
and subsequent readiness on the same observation/Session/Host/Shell. The other
two authorized windows and terminal draft must remain unchanged. The original
owner Configure reassociation stage follows afterward, in its original order,
as do every original withdrawal, original-PTY and cleanup check. None is skipped.

This manual stage precedes `reassociate()` deliberately. The coordinator's
separate `rec60a` observation on `b2c1fdd3b` already showed one Configure, four
report samples, no captured transition, then two retired/cleared views and an
unaffected independent view. That is not a manual-refresh result and is not
reclassified here. If manual refresh becomes green while that later stage
remains red, the whole fixture must still fail and retain the distinct evidence.

On the authorized z9 macOS GUI executor, build one matching desktop with the
same minimal features (existing combined `browser,qa,ghostty-vt` also works):

```sh
cargo build --release --locked --offline -p khor-desktop --features qa,ghostty-vt
python3 -BS tests/desktop/records.py "$BIN_DIR" "$SOURCE_DIR" "$NEW_PRIVATE_ROOT"
```

BIN_DIR contains the rebuilt desktop and the unchanged matching Node and Session
Host; SOURCE_DIR is this tree. Use a new private root. No Simulator, external
site, login, global keyboard/mouse or unrelated window is involved. The original
three owned windows are reused. RED is expected at
`actual_manual_refresh_cleared_original_body_before_replacement`, with
`manual-refresh.json` showing a positive verified before body and zero/invisible
after body. A missing handler or unconfirmed baseline is a different failure,
not that RED. Eventual ready is never substituted for the immediate observation.
The original product and fixture deadlines are not changed or artificially held.

Pure controls, without GUI/process/network execution:

```sh
python3 -BS -m unittest discover -s tests/desktop -p test_records_reassociation.py
```

Actual native RED and subsequent GREEN require independent executor evidence;
the source-only machine performs no build or GUI run.


## Confirmed native RED and narrow manual GREEN candidate

The independent native RED used `b4189649c`: serial 13, verified visible original
fixture body 1658 bytes, immediately invisible/zero bytes after the actual
handler, with focus/scroll unchanged and neither view retired. No owner
Configure had run yet. This is the manual reset's clear, independently of the
later reassociation failure.

The manual GREEN candidate preserves only an active, unblocked, visible,
non-retired previously confirmed snapshot. It reuses the existing reload
lifecycle, detaches/closes the old reader, requests a fresh snapshot and replaces
only after the existing complete-reply path. It does not focus the view again.
Repeated refresh while replacement is pending is coalesced. Cold/empty and
retired/withdrawn views retain their original reset behavior; confirmed
revocation still immediately retires/clears. No source configuration, grant,
terminal input or product deadline is changed. The separate inner-reply
reassociation failure remains outside this manual commit and must not be
reported as fixed by a passing manual stage.


## Real cold page and first normal owner association

The additive cold case reuses the existing `other` window and its original
Session/profile. Only that profile's original first Configure is deferred:
its real Shell and synthetic history already exist, but no observation has
been configured when the normal records toggle is selected. The other two
windows, manual-refresh stage, normal replacement, explicit withdrawal and
original-PTY checks remain, with no added window or lowered criterion.

Before the one normal Configure, the same real records page must report
`cold_wait_confirmations > 0`, `records_active=true`, `source_seen=false`,
`blocked=false`, the actual first-source waiting notice, no source, no visible
body and not retired. The QA-only counter
increments ONLY when a successful public Info(None) result has been consumed
by the same active UI epoch's cold branch. The initial blank snapshot has zero
and cannot pass. No sleep, fake result or direct metadata edit creates this
premise. The normal toggle is available for non-native Runtime Sessions before
an observation exists; raw control is not held in this fixture.

The owner then submits that profile's original Configure once with expected
None and unchanged authorized synthetic spec. Only its same request's Receipt
is queried. Without a second toggle, manual refresh or new window, the page
must automatically display the first confirmed binding and fixed profile-1
marker. Window PID, Session generation, original Host/Shell and terminal draft
must remain identical. `cold-first-association.json` retains only positive
outcomes and the actual completed-Info observation count, not identities/text.
A retired or blocked page cannot stand in for this cold waiting state.

Use the SAME native command above with a newly rebuilt matching `qa` desktop
and fresh root. No new feature, provider ABI or separate driver is introduced.
Pure `test_records_reassociation.py` adds early-snapshot rejection, cold versus
withdrawn distinction, original-window/process/draft pins and first configured
body requirements. Source-only controls do not claim the native cold case passed.
