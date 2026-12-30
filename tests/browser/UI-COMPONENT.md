# P4.4 offline browser-component lifecycle

Base9274df686. This is UI component coverage, not QUIC/Relay, authorization,
real network recovery, real user input or pixel/scroll-position evidence.
The existing model/pipe tests already cover original URL/exit/ticket retention,
old events after deadline/revocation, explicit-only Retry and bounded cleanup.
The native controller additionally needs stopped initialization and duplicate-stop
coverage: transportLost originally cleared expected navigation but did not retire
its ticket, so later initialization could call the same load() again.

Build only in the executor's existing isolated macOS SDK environment, with a
fresh owned0700 PROBE_LAB. Keep the currently frozen production binaries separate.

```sh
python3 -BS tests/browser/build_probe.py --root "$PROBE_LAB" --entry component
"$PROBE" before-start "$PROBE_LAB"
"$PROBE" repeat-stop "$PROBE_LAB"
"$PROBE" after-close "$PROBE_LAB"
```

Expected original REDs: retired_initialization_started_a_load;
stop_report_was_not_once. Expected negative PASS: after-close. The actual
BrowserViewController is linked, not a duplicate test model. The probe never
mounts a window or runs a page: on .loading it exits synchronously from the event
callback **before** production WKWebView.load is invoked, including the RED.
The fixed loopback URL is never contacted. Inputs are only fixed case and this
owned private rules directory; output contains only reviewed labels/booleans.
No default store, system proxy, user browser, external host or device is accessed.

The GREEN must make original-ticket stop idempotent and refuse every later load
for that ticket, including content-rule completion. Only the existing explicit,
validated navigate/reconnect with a different ticket may re-enable navigation.
Do not turn the normal soft loading notice into an invented hard timeout. Keep
all existing original deadlines, native callback identity checks and no replay.
The independent retry_view fixture remains required for actual retained WebView
and document/viewport evidence; these offline controls do not claim that result.
No local SDK/Rust compilation or external execution is performed on MacLab.

## Opt-in retained native viewport

The existing retry_view fixture additionally accepts --viewport. Its original
synthetic document alone is tall HTML. The public owning WKWebView evaluation
API sets a fixed synthetic scroll offset, then measures the same view/document
and its nonzero scrollY before and after transportLost. Only fixed booleans and
bounded integer offsets enter its extra retained_position stage; no document
text, URL, credential or user state is logged. An unmounted/replaced view, zero,
changed/missing position or unexpected field fails. The same expected GET/POST
counts remain, including one initial GET before/after retention. Its normal
fixture and all global/stage deadlines are unchanged without the option.

```sh
python3 -BS tests/browser/test_component_state.py
python3 -BS tests/browser/test_native_proof.py
python3 -BS tests/browser/build_probe.py --root "$RETRY_BUILD" --entry retry
python3 -BS tests/browser/retry_view.py --binary "$RETRY_PROBE" --root "$RETRY_LAB" --viewport
cargo test --locked --offline -p khor-workbench --lib browser
cargo test --locked --offline -p khor-desktop --features browser --lib browser_client
```

RETRY_BUILD and RETRY_LAB are separate fresh owned0700 directories. The native
fixture uses only its existing private synthetic loopback target/proxies and
same component; it is not a physical mouse/scroll gesture, pixel screenshot,
GPUI complete-window test or physical network change proof. This opt-in is a
component acceptance run for the remote executor, never executed on MacLab.

## Native stopped-ticket GREEN

The lifecycle fix adds one private stopped-ticket flag. transportLost retires it
and clears expected navigation **before** stopLoading, so even a synchronous
cancellation callback cannot become another current page failure. Repeated stop
is idempotent. The shared load() guard rejects a stopped ticket, including later
content-rule compilation completion; it does not turn that completion into a
new navigation. Existing explicit replace() clears the flag only after all old
mount/readiness/new-ticket/origin checks succeed. No network/authority logic,
proxy configuration, hard/soft timeout, public API, app layout or appearance is
changed. The original WebView/DOM remain attached and the stale delegate guards
continue rejecting old view/navigation identities.

Run the frozen RED78f069854 separately before this GREEN, then all three native
component cases, existing model/pipe tests and the opt-in retained viewport test.
The MacLab checks are Python controls/AST and diff only; actual Swift/WebKit
compilation and behavior remain the executor's independent validation. No native
success, pixel rendering, true network recovery or physical device result is
claimed from the source checks.

## Explicit Retry before native rules are ready: independent RED

The production BrowserClient accepts an explicit Retry and rechecks its original
scope before sending reconnect. The old native replace() rejected rulesReady=false,
which could kill the renderer during otherwise valid early UI initialization.
This is separate from transport and does not justify granting a new scope.

Run the component probe's new early-retry case on this frozen RED. It constructs
the actual borrowed Controller but deterministically does not start its rule
compilation, retires the old ticket, then supplies a same-origin explicit new
ticket. Expected RED: early_retry_rejected. The GREEN must stage that explicit
intent and load only its new ticket when the same immutable-origin/controller
rules are ready. It exits synchronously at that loading callback, before actual
WKWebView.load, and has one fixed five-second component-test ceiling. There is
no target request, external service or real authorization grant in this control.

```sh
"$PROBE" early-retry "$PROBE_LAB"
```

Current production loading callbacks only enqueue pipe records and cannot
synchronously invoke stop/close/replace; browser-embed is a separate no-navigation
spike. Thus a reentrant loading handler is not claimed as a reproduced current
product path. Existing UI identity/expiry guards and all no-replay tests remain.

## Early explicit Retry GREEN

The native initializer is now idempotent per controller. A validated explicit
new ticket may replace its desired view before content rules finish; it stages
that intent and does not perform a network load until ready. Rules are tied to
the controller's immutable original origin, not a page ticket. Completion may
therefore install them on the current view of that **same** controller and call
the existing stopped-ticket load guard. It never reuses the old desired URL,
allows a new origin/exit, or revives a still-stopped ticket. A closed/deallocated
controller still removes its own list. Failed initialization reports failure and
can only be retried through another explicit intent; it never retries itself.
The existing native page/navigation/ticket identity fences are unchanged.

The historical6ad702890 used an invalid numeric borrowed origin and cannot reach
the intended assertion. Preserve it as an invalid probe record; use the corrected
RED ref (based on4b227501d) for early_retry_rejected, then verify early-retry and the original
three component cases against this GREEN. The new positive completes only on
loading(component.2) after its one explicit retry and exits before WKWebView.load.
This is a normal UI lifecycle fix, not a network recovery mechanism. Current
production loading callbacks are asynchronous pipe producers; no hypothetical
synchronous-reentry mechanism was added. The original component and viewport
controls plus model/private-pipe failure/retry suite remain required.

## Probe origin guard

Only early-retry uses borrowed.test:1, the existing fixtures' valid synthetic DNS
origin, with matching authority. The proxy address remains127.0.0.1:1. The other
three local cases retain their original loopback URL and do not enter the borrowed
origin parser. No DNS or page request occurs: loading terminates the probe before
WKWebView.load. Run test_component_origin.py as a static wiring guard; it is not
a substitute for the native origin_policy and component probes.

## Opt-in partial first document

`retry_view.py --partial-viewport` reuses the same native retry probe, synthetic
origin, private loopback HTTP/proxy pair and original global30s child ceiling.
It cannot be combined with --native-proof; run pixel-proof separately. The first
**single GET** writes headers and a tall fixed HTML prefix (original-page plus
an inert bounded comment), then holds the final closing tags. Public owning
WKWebView DOM reads, under one fixed2s test-only readiness ceiling, require that
this original view is still loading and its synthetic prefix has a scrollable
body. No load/retry is issued by that observation. Missing prerequisites fail.

Only while that same suffix remains withheld, the existing retention command
sets/measures nonzero scrollY, calls transportLost once, and requires the same
mounted view, original DOM and unchanged scrollY. Its separate fixed-schema stage
includes loading_before_stop=true. The harness then releases the owned handler
for cleanup and performs the existing **explicit** refresh/stall/retry controls.
The final original GET/refresh/POST counts are unchanged; it cannot certify
retention using a repeated first request or a fully received document.

```sh
python3 -BS tests/browser/build_probe.py --root "$RETRY_BUILD" --entry retry
python3 -BS tests/browser/retry_view.py --binary "$RETRY_PROBE" --root "$RETRY_LAB" --partial-viewport
```

Use fresh owned0700 build/lab directories as above. This proves a partial-DOM UI
component lifecycle only: no actual packet-loss recovery, permission renewal,
QUIC/Relay, retained original transport, physical scroll, pixels, system device or
whole GPUI app claim. The app-owned DOM read exposes no arbitrary page text in
reports. No product code, network implementation or production deadline changes.
Python controls reject unheld/completed/replayed setup, false loading, changed
position, replaced view, missing fields and unreviewed fields. Actual WebKit
behavior still requires independent native execution; MacLab did not run it.
