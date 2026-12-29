# Ordinary browser progress: actual-window red fixture

Baseline `7429496f3`. No product changes in this test commit. On an unlocked QA
Mac use the actual `browser,qa` desktop build and matching khor-route; the app
must include the packaged native browser helper. Only private synthetic pages,
fresh identities, a fixed loopback exit and an exclusive app/cache are used.
No installed browser, normal profile, history, clipboard or external site is read.

```
python3 -B tests/browser/progress_window.py --desktop /absolute/bin/khor-desktop \
  --route /absolute/bin/khor-route --root /short/new-private-root --case all
```

Run root must not exist and must be shorter than 55 encoded bytes. Capture must
be permitted for the QA app. The script uses the existing QA render-to-image
path for GPUI and the existing owned_window.swift metadata selector plus
`screencapture -l` for precisely one direct-child helper window, validated by
its exclusive cache executable path. Never substitute a display capture. Only
synthetic content is in these windows. A missing/ambiguous native window or
capture denial is failed evidence, not a pixel pass. The Swift metadata script
runs only on the QA Mac; source checkout did not compile or open any window.

Five independent leaves cover four product risks:

- first-open and navigate: target receives one GET but withholds headers. At
  5.5s from explicit action, expect exact soft status
  `网页仍在载入。可以继续等待、重试或关闭。`. It must not be transport failure. Release the
  same request and require Ready, without another GET. Ordinary Navigate uses
  the existing worker fence to avoid accepting the previous Ready.
- partial: real response headers and body prefix arrive, then body is held.
  Same 5.5s soft-state expectation; release the healthy original body and require
  Ready without replay. This is delayed completion, not proof of packet inactivity.
- keepalive: real HTTP/1.1 complete document with an unclosed connection. Require
  Ready continuously through 35s and one GET. If the native stack closes its
  connection before 29s, mark prerequisite-not-reached rather than claim the
  Host's 30s issue was exercised. Existing Host timeout is not modified.
- late-get: a received old GET is held while ordinary navigation commits /new.
  Release the old response, require Ready and /new still selected, exact three
  GET paths and preserve before/after native screenshots. Independently inspect
  that NEW PAGE remains; URL/state alone is not a DOM pixel assertion.

Each leaf gets separate Hosts, GPUI process, task, profile, target and screenshots.
The original selected Task/result must remain unchanged. On failure retain
failure-state and owned screenshots when possible; summary remains red and all
other leaves still run. Native pixel interpretation is an independent reviewer
step; the script does not claim screenshot content automatically verified.
The raw private report contains only this synthetic fixture's values.

Expected baseline red: missing soft status in first-open/navigate/partial.
Keepalive is a suspected independent red requiring this real reproduction;
never suppress AccessBlocked, true transport failure or revocation to turn it
green. Late-response fencing should already pass and is a regression control.
No five-second soft timer may cancel a healthy request; explicit Retry/Close,
original scope reauthorization and Host absolute 30s limits remain unchanged.

Static preparation checks do not establish native execution. Preserve exact
source/binary hashes and first run's summary/images, including preparation errors.

### Permission-free observation mode

Append `--controls-only` to the command when native window capture is unavailable.
Default strict behavior is unchanged. This mode returns immediately after the
existing GPUI render-to-image and private state snapshot: it runs no pgrep/ps,
Swift window metadata selector or screencapture. It neither requests nor expands
screen-recording permissions. `native_pixels:null` and
`native_late_reply_verified:null` explicitly retain missing native evidence.

Exact real target GETs, worker fenced state/Ready observations and original Task
checks still run. A missing soft state is classified exactly as
`failure:five_second_soft_state_missing`, even though native capture is skipped.
Late-get can report `controls_and_protocol_passed:true`, but remains
`passed:false, unverified:late_reply_native_pixels` in controls-only mode.
State/URL alone cannot establish that stale pixels did not cover the new page.
Keep all original logs and failed capture evidence; do not replace a strict
failed run with this limited observation as a full acceptance pass.

### Separate soft-notice candidate

The follow-up product candidate adds a five-second completion notice to initial
and ordinary navigations. It keeps healthy transfer, lease and current ticket
alive; the text does not claim exit failure or byte-level inactivity. A current
response header does not cancel this completion notice. Current success/error
ends it, and a later commit/location cannot erase an already shown incomplete
notice. Explicit Retry retains its original hard first-response budget; Close
and original-scope authorization remain unchanged. Host 30s behavior is untouched.

The candidate deliberately does **not** suppress a TimedOut/AccessBlocked event
on a completed page. Keepalive remains a separate real-window investigation;
only evidence of that specific case can justify a narrower follow-up fix.
No raw target HTTP was fetched by this development environment.

The confirmed z9 controls-only baseline showed ordinary loading at 5.5s in all
three delayed-completion leaves. The completed keepalive leaf remained healthy
through 35s: no keepalive-error suppression is justified by that run. Late-get
observed its three real GETs and current URL, but native pixels remain unverified.

The notice wording is now `网页仍在载入。可以继续等待、重试或关闭。`.
Eligibility requires a current Loading generation with no hard Retry watchdog
pending. The existing Retry button and Close remain available; this invitation
never means a revoked or replaced authorization may be retried without checking.
An explicit Retry awaiting its first response cannot be covered by this soft
notice, even if the soft timer becomes ready slightly earlier. After a real
response it can describe unfinished body loading without cancelling it.
