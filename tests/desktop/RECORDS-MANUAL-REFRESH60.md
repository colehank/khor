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
