# P4.4 owned evidence

Existing `desktop_peer.py` stdin `capture` targets the owned GPUI browser controls
through `browser_window`'s `render_to_image`, not a display screenshot. It can
show the selected exit and status text. It cannot prove the separate native
WebKit page's pixels. `status` currently omits active_exit, status and notice;
read the existing private gui.json via the helper below to preserve those fields.
Use fresh serial captures after each state change; a positive glyph count alone
is not evidence that labels or the old page are correct.

With the fixture paused at each stage, run:

```
python3 -B tests/browser/owned_evidence.py --report RUN/gui.json \
  --owned DESKTOP_PID:/absolute/exclusive/RUN/gui.json \
  --owned HOST_PID:/absolute/exclusive/RUN/data \
  --owned HELPER_PID:/absolute/exclusive/RUN/cache \
  --output RUN/opened-cost.json
```

Supply only PIDs actually launched by this fixture, and the marker actually in
that process argv. The helper checks each explicit PID twice and refuses mismatch;
it never inventories, signals, or reads other processes. Output deliberately
reports **incomplete**, including when the supplied subset looks plausible:
WebKit XPC descendants cannot be attributed from this information. Do not call
its RSS sum whole-group cost or unique physical memory. Preserve per-process
samples at idle, opened, outage, retry, revoke and closed. CPU is ps lifetime
average, not interval CPU. Use exclusive private run directories and umask 077.

For the native page, first confirm the native helper PID with the marker-checked
resource command. On the QA Mac, run `swift tests/browser/owned_window.swift PID`.
It emits only window numbers/bounds/layers for that explicit PID; no titles or
other application window data. Choose the visible layer-zero owned window and
immediately run `screencapture -x -l WINDOW_ID RUN/native-opened.png`. Recheck
PID and window ownership before every capture. Do not capture the display or
an unconfirmed window; if ownership changed, discard the attempt. Screen capture
permissions may require operator action. No GUI actions were run in source-only
validation. The metadata helper does not prove window content: inspect captured
pixels independently.

Collect GPUI controls + native window + report + provider GET count together at:
opened (correct exit label and fixture marker), stalled (old marker retained),
failed (original-exit warning), restored explicit retry (new marker), revoked
(no successful GET, clear warning), and close (owned windows/processes gone).
Report any missing screenshot, unconfirmed PID, or WebKit attribution as an
acceptance gap rather than a complete pass. Keep page/exit text private: this
helper preserves fixture report values and is not a redaction system.

Synthetic checks: `python3 -B -m unittest discover -s tests/browser -p test_owned_evidence.py`.
