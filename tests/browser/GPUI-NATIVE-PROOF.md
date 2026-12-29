# GPUI-owned synthetic native evidence

This opt-in supplements GPUI control images with two `WKWebView.takeSnapshot`
images from the **actual bundled helper owned by that GPUI browser client**.
It does not capture the whole composited window, screen, other windows, WebKit
processes or real browsing history. The standalone `retry_view.py` component
proof remains separate. Neither controls-only nor the standalone proof proves
this actual GPUI-owned view's pixels.

The source machine must not build or run GUI. On the authorized QA Mac, build
`khor-desktop` with `browser,qa` and the existing `route` helper. Run Rust controls
on that build machine (macOS only):

```
cargo test -p khor-desktop --features browser,qa --lib browser_client::native_proof::tests
cargo clippy -p khor-desktop --features browser,qa --all-targets -- -D warnings
```

Use a new short, absolute, private RUN path (the fixture rejects existing roots):

```
python3 -B tests/browser/progress_window.py --desktop /absolute/khor-desktop \
  --route /absolute/route --root /absolute/NEW-RUN --case late-get --native-proof
```

No system screenshot command, window inventory, screen recording or accessibility
permission is used in this mode. It neither unlocks nor activates the system to
bypass lock protection. WebKit may refuse/return blank pixels while locked;
that remains a red/unverified run, never a synthesized image or controls pass.
The default strict and `--controls-only` modes retain their existing boundaries.

## Capability and limits

Non-QA release builds omit the Rust module/CLI/commands and Swift implementation. Ordinary QA
runs have no capability. Explicit acceptance startup requires exact report,
command, manager, cache and synthetic selected-task paths under an owned 0700
canonical root. The manifest and selected task must be owned, regular 0600 files,
not links. The manifest has only version, loopback fixture port and a random
256-bit nonce. The nonce is bound to the synthetic HTML, private helper marker
and command; it is not exported in evidence metadata. Only the bundled helper,
a granted loopback exit and exact `http://borrowed.test:PORT/new` are eligible.
There is no arbitrary JS, URL, output path or general capture command.

The native side validates its private marker, exact URL, current controller,
window, WebView, ticket, committed/loaded response, synthetic body **and nonce**.
It repeats eligibility checks around asynchronous DOM/snapshot work. The second
image must use the same WebView/ticket as the first. Old, uncommitted, loading,
failed, revoked or expired completions cannot publish. The GPUI callback also
checks its own navigation epoch; the Rust pipe checks ticket, state and deadline.
No business navigation, retry, timeout or Host authorization is changed.

Only before then after can capture, once each, including failed attempts. Each
callback has a two-second monotonic eligibility budget; images are bounded to
2048 × 2048, 8 MiB, decoded RGBA and nonblank pixels. Only two fixed 0600 PNG
names may be created with exclusive creation. Temporary native PNGs are removed
after publication; the existing client temporary directory is removed on close.
The two evidence PNGs remain in the private run directory for review and are
removed only by its owner after retaining the desired evidence. No new poll,
background capture or dependency is added.

## Evidence and separate outcomes

Review `late-get/result.json`, `native-before-state.json`,
`native-after-state.json`, `native-revoked-state.json`, the GPUI controls images
and the two `qa-native-proof-{before,after}.png` files. The fixture confirms exactly
three target GETs (`/seed`, `/late`, `/new`), new-page readiness before and after
releasing the held old response, same native instance/generation, NEW PAGE body
and equal PNG SHA-256 values. The target writes headers and body in one checked
write plus successful flush. These outcomes are deliberately distinct:

- `write_completed`: `native_late_reply_verified=true`; original response was
  actually written to the target's socket. This does not prove WebKit consumed
  those bytes, only that the new pixels survived the released late response.
- `peer_cancelled`: `native_cancel_retention_verified=true` and
  `native_late_reply_verified=false`; the old request was cancelled, so late
  response overwrite was **not** exercised. Never count this as a late-write pass.
- Short write/other error/missing completion remains red and logs are retained.

Finally the fixture revokes the real exit grant and explicitly retries the
**same original exit and URL** using the existing GUI retry action. An idle
completed page has no online request and does not immediately learn remote
revocation. The retry must reach real ExitUnconfirmed within the same eight-second
wall budget (including action acknowledgement), retaining original URL/exit. No
new discovery, local selection or URL open is used. It then requests the revoked
slot and requires `snapshot_taken=false`,
only two images and no further GET. The revoked slot records refusal only; it
cannot take an image. Failure/cleanup logs and raw state survive red runs.

Lightweight controls on the source machine:

```
python3 -B -m unittest discover -s tests/browser -p 'test_*native_proof.py'
```

These Python controls check completed/cancelled/short/unknown writes and file
metadata controls. The Rust tests exercise production capability, URL, renderer,
loopback, nonce, ordering, rate and marker boundaries; they require the authorized
build machine. Actual WebKit lifecycle, stale completion, revocation and pixels
still require the real QA Mac run above; static checks do not certify them.


### Permission observation boundary

A QA snapshot checks the client/native **observed** permission and lifecycle
state; it does not independently fetch current remote authorization. Between a
remote grant withdrawal and an actual business recheck, an idle completed page
can remain Ready and a still-unused before/after slot could capture its already
rendered **synthetic-only** document. Such a capture is not proof of fresh grant
validity. After explicit original-exit retry reports denial, the snapshot is
refused; the retry cannot reach the target GET or revive the old scope. Its
navigation epoch clears in-memory proof rows, so the preserved before/after
state files are the historical two-time evidence, not a claim about current
permission. Native view/ticket remains the original when authorization fails
before remount. Release/non-acceptance runs have no snapshot capability, and
this test adds no product permission, remote data fetch or background check.

`result.phase` identifies grant withdrawal, explicit original retry, permission
confirmation, native refusal, no-extra-GET or image-count failure. A confirmation
timeout remains red with its state/logs; it is not reported as snapshot failure
or masked by extending the gate. Final process shutdown also rechecks GET count.
