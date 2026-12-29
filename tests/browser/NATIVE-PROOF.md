# Synthetic native component proof without display capture

This branch is based on `ec109972b`. It extends only the existing dedicated
retry fixture and builder. Product code/build.rs, installed helper, protocol,
profile and default/release build remain unchanged. Snapshot code is guarded
by `KHOR_NATIVE_PROOF`, defined only for the new explicit `native-proof` test
entry; ordinary `retry` compiles it out. No permissions or entitlements are added.

On the authorized unlocked macOS QA machine, with two new private directories:

```
mkdir -m700 "$QA_ROOT/native" "$QA_ROOT/run"
python3 -B tests/browser/build_probe.py --entry native-proof --root "$QA_ROOT/native"
python3 -B tests/browser/retry_view.py --native-proof \
  --binary "$QA_ROOT/native/ProxyProbe.app/Contents/MacOS/probe" --root "$QA_ROOT/run"
```

QA_ROOT must already be exclusive, owned and 0700. The existing loopback target,
credentialed proxies and actual production BrowserViewController are reused.
No system screenshot, window enumeration, generic JS command, arbitrary output
path, real browsing profile, external origin or clipboard is exposed. The only
native-proof start origin is exact `http://borrowed.test:PORT/page` without query
or fragment. Commands can select only two fixed artifact names, at most twice.
They write only `rules/qa-native-proof-{before,after}.png` using exclusive no-follow
0600 opens under the original private rules directory. Each image is capped at
8MiB and 2048x2048, with >100 nonwhite pixels required. This adds no idle sampler,
new dependency or product resource budget. The fixture's existing 30s overall
expiry is unchanged.

## Evidence ordering

The target's second GET must **arrive before retry** and remain held. The third
GET commits replacement-page. On that exact displayed WKWebView, a fixed
synthetic DOM comparison must match replacement-page; takeSnapshot captures
its own rendered content and writes the first PNG. The target then releases its
held old response. In proof mode, a BrokenPipe/reset during that write does NOT
count as demonstrated late release: it is retained as a failed premise rather
than claim stale-response rendering was exercised. A completed server-side write
still does not prove WebKit consumed those bytes or invoked a stale delegate.
It proves the fixture actually attempted/completed release through its old socket.

After the target confirms successful old response write/flush, the driver repeats
the fixed DOM check and takeSnapshot on the **same WKWebView object, ticket,
window and URL**. Both PNGs are retained for independent comparison. Nonblank
pixels and DOM match are checked; a reviewer must still inspect that the pixels
show replacement-page. Automatic assertions do not perform OCR or prove an old
callback was actually delivered after cancellation.

Shared eligibility is checked before DOM evaluation and again after DOM and
snapshot callbacks. It rejects pending/uncommitted views, old view identity,
wrong ticket, wrong URL, not-visible/unattached window, duplicate concurrent
snapshot and callbacks older than two monotonic seconds. A real production
transportLost event invalidates proof eligibility. Runtime negative controls
exercise old view, wrong ticket, expired issue time, in-flight duplicate and
uncommitted replacement. After the two valid captures, transportLost is invoked
and another proof is refused. This is the component's revocation callback fence,
not independent remote Host grant-revocation evidence.

Output explicitly says native_component_only=true and
gpui_full_window_verified=false. Pair this evidence with the separate real GPUI
controls-only progress run; neither alone proves an integrated whole-window
capture. The test uses self-owned proxy fixtures, not the Host authorization
path; retain the real-Host q4br19 revocation and G3 outage results separately.

## Local controls

```
python3 -B -m unittest discover -s tests/browser -p test_native_proof.py
```

These test cancelled-write exclusion and private artifact-file controls, not
WebKit execution. Source-only validation did not compile Swift, render windows
or access any device. Preserve the first red and all original artifacts; do not
rerun a cancelled old-response premise until it happens to look green.
